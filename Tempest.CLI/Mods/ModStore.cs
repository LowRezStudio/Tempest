using System.Buffers;
using System.Collections.Concurrent;
using System.IO.Compression;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace Tempest.CLI.Mods;

/// <summary>
/// Shared, content-addressed mod store (<c>&lt;store&gt;/&lt;modId&gt;/&lt;hash16&gt;</c>).
/// Multiple game instances referencing the same mod bytes share a single copy on disk.
/// Reference counts live in <c>refs.json</c> inside the store root.
/// </summary>
public static class ModStore
{
    public const string CompleteMarker = ".tempest-store-complete";
    private const string RefsFileName = "refs.json";
    private const string LockFileName = ".store.lock";

    public readonly record struct StoredMod(
        string StoreKey,
        string StoreDir,
        bool Reused,
        IReadOnlyDictionary<string, (long Length, string Sha256)>? FileHashes = null);

    private static string RefsPath => Path.Combine(TempestPathUtility.GetGlobalModStoreDirectory(), RefsFileName);

    private static async Task<IDisposable> AcquireLockAsync()
    {
        var root = TempestPathUtility.GetGlobalModStoreDirectory();
        Directory.CreateDirectory(root);
        var lockPath = Path.Combine(root, LockFileName);
        var deadline = DateTime.UtcNow.AddSeconds(30);
        while (true)
        {
            try
            {
                return new FileStream(lockPath, FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None);
            }
            catch (IOException) when (DateTime.UtcNow < deadline)
            {
                await Task.Delay(50);
            }
        }
    }

    /// <summary>Deterministic 16-hex-char content hash over sorted <c>(lowerPath, len, sha256)</c> tuples.</summary>
    public static string ComputeTreeHash(IEnumerable<(string RelativePath, long Length, string Sha256)> items)
    {
        var sb = new StringBuilder();
        foreach (var (rel, len, sha) in items.OrderBy(i => i.RelativePath, StringComparer.OrdinalIgnoreCase))
        {
            sb.Append(rel.Replace('\\', '/').ToLowerInvariant())
                .Append('\0')
                .Append(len)
                .Append('\0')
                .Append(sha.ToLowerInvariant())
                .Append('\n');
        }
        return Convert.ToHexStringLower(SHA256.HashData(Encoding.UTF8.GetBytes(sb.ToString())))[..16];
    }

    /// <summary>
    /// Extract a mod archive from disk into the shared mod store in a single parallel streaming pass,
    /// computing SHA-256 hashes (and verifying <paramref name="expectedChecksums"/>) while inflating.
    /// When the archive already exists in the store, verifies in memory across multiple cores with zero disk writes.
    /// </summary>
    public static async Task<StoredMod> EnsureFromFileAsync(
        string archivePath,
        string modId,
        IReadOnlyDictionary<string, string>? expectedChecksums = null,
        Func<string, bool>? keeps = null,
        Action<double, string>? progress = null)
    {
        var sanitizedId = SanitizeModId(modId);
        var fullArchive = Path.GetFullPath(archivePath);
        const int bufferSize = 256 * 1024;

        var entryList = new List<(int Index, string RelativePath, long Length)>();
        var sealHashes = new Dictionary<string, (long Length, string Sha256)>(StringComparer.OrdinalIgnoreCase);

        using (var fs = new FileStream(fullArchive, FileMode.Open, FileAccess.Read, FileShare.Read, bufferSize, FileOptions.SequentialScan))
        using (var archive = new ZipArchive(fs, ZipArchiveMode.Read))
        {
            for (var i = 0; i < archive.Entries.Count; i++)
            {
                var entry = archive.Entries[i];
                if (ModV2Installer.IsDirectoryEntry(entry)) continue;
                var rel = entry.FullName.Replace('\\', '/');
                if (keeps != null && !keeps(rel)) continue;

                if (expectedChecksums != null && !ModSigning.IsSealEntry(rel) && !expectedChecksums.ContainsKey(rel))
                    throw new Exception($"File '{rel}' is not present in CHECKSUMS.");

                if (expectedChecksums != null && ModSigning.IsSealEntry(rel))
                {
                    await using var s = entry.Open();
                    var h = Convert.ToHexStringLower(await SHA256.HashDataAsync(s));
                    sealHashes[rel] = (entry.Length, h);
                }

                entryList.Add((i, rel, entry.Length));
            }
        }

        var totalBytes = Math.Max(1L, entryList.Sum(e => e.Length));
        var workers = Math.Min(Math.Clamp(Environment.ProcessorCount, 2, 12), Math.Max(1, entryList.Count));

        // LPT ordering: start the largest files immediately across all workers to eliminate tail latency.
        var scheduled = entryList.OrderByDescending(e => e.Length).ToArray();

        // Fast zero-write reuse path when CHECKSUMS are present and the target store entry already exists.
        if (expectedChecksums != null)
        {
            var candidateItems = new List<(string RelativePath, long Length, string Sha256)>(entryList.Count);
            foreach (var (_, rel, len) in entryList)
            {
                if (sealHashes.TryGetValue(rel, out var sh))
                    candidateItems.Add((rel, len, sh.Sha256));
                else
                    candidateItems.Add((rel, len, expectedChecksums[rel]));
            }

            var candidateHash16 = ComputeTreeHash(candidateItems);
            var candidateKey = $"{sanitizedId}/{candidateHash16}";
            var candidateDir = TempestPathUtility.GetStoreModDirectory(candidateKey);

            if (File.Exists(Path.Combine(candidateDir, CompleteMarker)))
            {
                long doneBytes = 0;
                var lastPct = -1;
                var nextIdx = -1;
                using var cts = new CancellationTokenSource();
                var ct = cts.Token;

                var verifyTasks = Enumerable.Range(0, workers).Select(_ => Task.Run(() =>
                {
                    using var wfs = new FileStream(fullArchive, FileMode.Open, FileAccess.Read, FileShare.Read, bufferSize, FileOptions.RandomAccess);
                    using var wz = new ZipArchive(wfs, ZipArchiveMode.Read);
                    var buf = ArrayPool<byte>.Shared.Rent(bufferSize);
                    try
                    {
                        while (!ct.IsCancellationRequested)
                        {
                            var idx = Interlocked.Increment(ref nextIdx);
                            if (idx >= scheduled.Length) break;
                            var item = scheduled[idx];
                            if (ModSigning.IsSealEntry(item.RelativePath))
                            {
                                var b = Interlocked.Add(ref doneBytes, item.Length);
                                ReportProgress(progress, b, totalBytes, ref lastPct, "Verifying mod files");
                                continue;
                            }
                            using var hasher = IncrementalHash.CreateHash(HashAlgorithmName.SHA256);
                            using var src = wz.Entries[item.Index].Open();
                            int read;
                            while ((read = src.Read(buf, 0, buf.Length)) > 0)
                            {
                                ct.ThrowIfCancellationRequested();
                                hasher.AppendData(buf, 0, read);
                                var b = Interlocked.Add(ref doneBytes, read);
                                ReportProgress(progress, b, totalBytes, ref lastPct, "Verifying mod files");
                            }
                            var actual = Convert.ToHexStringLower(hasher.GetHashAndReset());
                            var expected = expectedChecksums[item.RelativePath];
                            if (!string.Equals(actual, expected, StringComparison.OrdinalIgnoreCase))
                            {
                                cts.Cancel();
                                throw new Exception($"File '{item.RelativePath}' checksum mismatch! Expected: {expected}, Actual: {actual}");
                            }
                        }
                    }
                    finally
                    {
                        ArrayPool<byte>.Shared.Return(buf);
                    }
                })).ToArray();

                await Task.WhenAll(verifyTasks);

                var reuseHashes = new Dictionary<string, (long Length, string Sha256)>(candidateItems.Count, StringComparer.OrdinalIgnoreCase);
                foreach (var (rel, len, sha) in candidateItems)
                    reuseHashes[rel] = (len, sha);

                return new StoredMod(candidateKey, candidateDir, Reused: true, FileHashes: reuseHashes);
            }
        }

        // Single-pass parallel extract + SHA-256 + checksum verify into a staging directory on the store filesystem.
        var storeRoot = TempestPathUtility.GetGlobalModStoreDirectory();
        Directory.CreateDirectory(storeRoot);
        var staging = Path.Combine(storeRoot, $".staging-{sanitizedId}-{Environment.ProcessId}-{Guid.NewGuid():N}");
        try
        {
            Directory.CreateDirectory(staging);
            var createdDirs = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (var (_, rel, _) in scheduled)
            {
                var dest = ResolveUnder(staging, rel);
                var parent = Path.GetDirectoryName(dest)!;
                if (createdDirs.Add(parent))
                    Directory.CreateDirectory(parent);
            }

            var results = new (string RelativePath, long Length, string Sha256)[scheduled.Length];
            long doneBytes = 0;
            var lastPct = -1;
            var nextIdx = -1;
            using var cts = new CancellationTokenSource();
            var ct = cts.Token;

            var extractTasks = Enumerable.Range(0, workers).Select(_ => Task.Run(() =>
            {
                using var wfs = new FileStream(fullArchive, FileMode.Open, FileAccess.Read, FileShare.Read, bufferSize, FileOptions.RandomAccess);
                using var wz = new ZipArchive(wfs, ZipArchiveMode.Read);
                var buf = ArrayPool<byte>.Shared.Rent(bufferSize);
                try
                {
                    while (!ct.IsCancellationRequested)
                    {
                        var idx = Interlocked.Increment(ref nextIdx);
                        if (idx >= scheduled.Length) break;
                        var item = scheduled[idx];
                        var dest = ResolveUnder(staging, item.RelativePath);
                        using var hasher = IncrementalHash.CreateHash(HashAlgorithmName.SHA256);
                        using (var src = wz.Entries[item.Index].Open())
                        using (var dst = new FileStream(dest, new FileStreamOptions
                        {
                            Mode = FileMode.Create,
                            Access = FileAccess.Write,
                            Share = FileShare.None,
                            BufferSize = bufferSize,
                            PreallocationSize = item.Length > 0 ? item.Length : 0,
                        }))
                        {
                            int read;
                            while ((read = src.Read(buf, 0, buf.Length)) > 0)
                            {
                                ct.ThrowIfCancellationRequested();
                                dst.Write(buf, 0, read);
                                hasher.AppendData(buf, 0, read);
                                var b = Interlocked.Add(ref doneBytes, read);
                                ReportProgress(progress, b, totalBytes, ref lastPct, "Extracting mod files");
                            }
                        }
                        var actual = Convert.ToHexStringLower(hasher.GetHashAndReset());
                        if (expectedChecksums != null && !ModSigning.IsSealEntry(item.RelativePath))
                        {
                            var expected = expectedChecksums[item.RelativePath];
                            if (!string.Equals(actual, expected, StringComparison.OrdinalIgnoreCase))
                            {
                                cts.Cancel();
                                throw new Exception($"File '{item.RelativePath}' checksum mismatch! Expected: {expected}, Actual: {actual}");
                            }
                        }
                        results[idx] = (item.RelativePath, item.Length, actual);
                    }
                }
                finally
                {
                    ArrayPool<byte>.Shared.Return(buf);
                }
            })).ToArray();

            await Task.WhenAll(extractTasks);

            var hash16 = ComputeTreeHash(results);
            var storeKey = $"{sanitizedId}/{hash16}";
            var storeDir = TempestPathUtility.GetStoreModDirectory(storeKey);
            var fileHashes = new Dictionary<string, (long Length, string Sha256)>(results.Length, StringComparer.OrdinalIgnoreCase);
            foreach (var (rel, len, sha) in results)
                fileHashes[rel] = (len, sha);

            using var _ = await AcquireLockAsync();
            if (File.Exists(Path.Combine(storeDir, CompleteMarker)))
                return new StoredMod(storeKey, storeDir, Reused: true, FileHashes: fileHashes);

            await File.WriteAllTextAsync(Path.Combine(staging, CompleteMarker), hash16);
            MoveIntoPlace(staging, storeDir);
            return new StoredMod(storeKey, storeDir, Reused: false, FileHashes: fileHashes);
        }
        finally
        {
            if (Directory.Exists(staging))
            {
                try { Directory.Delete(staging, recursive: true); } catch { }
            }
        }
    }

    private static void ReportProgress(Action<double, string>? progress, long doneBytes, long totalBytes, ref int lastPct, string label)
    {
        if (progress == null) return;
        var pct = (int)Math.Clamp(doneBytes * 100 / totalBytes, 0, 100);
        if (pct == Volatile.Read(ref lastPct)) return;
        if (Interlocked.Exchange(ref lastPct, pct) < pct)
            progress(pct / 100.0, label);
    }

    /// <summary>Extract a mod archive into the shared mod store (or reuse an existing identical entry).</summary>
    public static async Task<StoredMod> EnsureFromArchiveAsync(ZipArchive archive, string modId, Func<string, bool>? keeps = null)
    {
        var sanitizedId = SanitizeModId(modId);
        var items = new List<(string RelativePath, long Length, string Sha256)>();
        var entries = new List<(ZipArchiveEntry Entry, string RelativePath)>();

        foreach (var entry in archive.Entries)
        {
            if (ModV2Installer.IsDirectoryEntry(entry)) continue;
            var rel = entry.FullName.Replace('\\', '/');
            if (keeps != null && !keeps(rel)) continue;

            await using var stream = await entry.OpenAsync();
            var hash = Convert.ToHexStringLower(await SHA256.HashDataAsync(stream));
            items.Add((rel, entry.Length, hash));
            entries.Add((entry, rel));
        }

        var hash16 = ComputeTreeHash(items);
        var storeKey = $"{sanitizedId}/{hash16}";
        var storeDir = TempestPathUtility.GetStoreModDirectory(storeKey);
        var fileHashes = new Dictionary<string, (long Length, string Sha256)>(StringComparer.OrdinalIgnoreCase);
        foreach (var (rel, len, sha) in items)
            fileHashes[rel] = (len, sha);

        using var _ = await AcquireLockAsync();
        if (File.Exists(Path.Combine(storeDir, CompleteMarker)))
            return new StoredMod(storeKey, storeDir, Reused: true, FileHashes: fileHashes);

        var staging = storeDir + $".staging-{Environment.ProcessId}-{Guid.NewGuid():N}";
        try
        {
            Directory.CreateDirectory(staging);
            foreach (var (entry, rel) in entries)
            {
                var dest = ResolveUnder(staging, rel);
                Directory.CreateDirectory(Path.GetDirectoryName(dest)!);
                await using var src = await entry.OpenAsync();
                await using var dst = File.Create(dest);
                await src.CopyToAsync(dst);
            }
            await File.WriteAllTextAsync(Path.Combine(staging, CompleteMarker), hash16);
            MoveIntoPlace(staging, storeDir);
        }
        finally
        {
            if (Directory.Exists(staging))
            {
                try { Directory.Delete(staging, recursive: true); } catch { }
            }
        }

        return new StoredMod(storeKey, storeDir, Reused: false, FileHashes: fileHashes);
    }

    /// <summary>Import an existing extracted mod directory (e.g. from <c>.tempest/v2/mods/&lt;id&gt;</c>)
    /// into the shared mod store (or reuse an existing identical entry).</summary>
    public static async Task<StoredMod> EnsureFromDirectoryAsync(string sourceDir, string modId)
    {
        var sanitizedId = SanitizeModId(modId);
        var fullSource = Path.GetFullPath(sourceDir);
        if (!Directory.Exists(fullSource))
            throw new DirectoryNotFoundException($"Mod directory not found: {sourceDir}");

        var (rawFiles, fileHashes, hash16) = await HashDirectoryAsync(fullSource);
        var storeKey = $"{sanitizedId}/{hash16}";
        var storeDir = TempestPathUtility.GetStoreModDirectory(storeKey);

        using var _ = await AcquireLockAsync();
        if (File.Exists(Path.Combine(storeDir, CompleteMarker)))
            return new StoredMod(storeKey, storeDir, Reused: true, FileHashes: fileHashes);

        var staging = storeDir + $".staging-{Environment.ProcessId}-{Guid.NewGuid():N}";
        try
        {
            Directory.CreateDirectory(staging);
            await Parallel.ForEachAsync(rawFiles, HashingOptions, (entry, ct) =>
            {
                var dest = ResolveUnder(staging, entry.RelativePath);
                Directory.CreateDirectory(Path.GetDirectoryName(dest)!);
                File.Copy(entry.FullPath, dest, overwrite: true);
                return ValueTask.CompletedTask;
            });
            await File.WriteAllTextAsync(Path.Combine(staging, CompleteMarker), hash16);
            MoveIntoPlace(staging, storeDir);
        }
        finally
        {
            if (Directory.Exists(staging))
            {
                try { Directory.Delete(staging, recursive: true); } catch { }
            }
        }

        return new StoredMod(storeKey, storeDir, Reused: false, FileHashes: fileHashes);
    }

    /// <summary>
    /// The entry this game uses for a mod whose record lost its store key: a Tempest from before V3
    /// saves mods.json without it. Null unless exactly one is the version that was installed, with its
    /// files as they were stored.
    /// </summary>
    public static async Task<StoredMod?> FindLostAsync(ModRecord mod, string resolvedGame)
    {
        var prefix = SanitizeModId(mod.Id) + "/";
        var gameKey = NormalizeGameKey(resolvedGame);
        List<string> keys;
        using (await AcquireLockAsync())
        {
            keys = LoadRefs()
                .Where(r => r.Key.StartsWith(prefix, StringComparison.OrdinalIgnoreCase)
                    && r.Value.Contains(gameKey, StringComparer.OrdinalIgnoreCase))
                .Select(r => r.Key)
                .ToList();
        }

        StoredMod? found = null;
        foreach (var key in keys)
        {
            var dir = TempestPathUtility.GetStoreModDirectory(key);
            if (!File.Exists(Path.Combine(dir, CompleteMarker)) || !IsVersionOf(mod, dir)) continue;
            var (_, fileHashes, hash16) = await HashDirectoryAsync(dir);
            if (!key.EndsWith("/" + hash16, StringComparison.OrdinalIgnoreCase)) continue;
            if (found != null) return null;
            found = new StoredMod(key, dir, Reused: true, FileHashes: fileHashes);
        }
        return found;
    }

    /// <summary>Whether a store entry holds the package of <paramref name="mod"/>: by its CHECKSUMS, else by the manifest's version.</summary>
    private static bool IsVersionOf(ModRecord mod, string storeDir)
    {
        var checksums = Path.Combine(storeDir, ModSigning.ChecksumsName);
        if (File.Exists(checksums))
            return string.Equals(mod.ManifestHash, Convert.ToHexStringLower(SHA256.HashData(Encoding.UTF8.GetBytes(File.ReadAllText(checksums)))), StringComparison.OrdinalIgnoreCase);
        var manifest = Path.Combine(storeDir, "manifest.toml");
        return mod.ManifestHash.Length == 0 && File.Exists(manifest) && ModV2Installer.ParseManifest(File.ReadAllText(manifest)).Version == mod.Version;
    }

    private static readonly ParallelOptions HashingOptions = new()
    {
        MaxDegreeOfParallelism = Math.Clamp(Environment.ProcessorCount, 2, 8),
    };

    /// <summary>The files of a mod folder (without the store's marker), their hashes, and the content hash its store key ends in.</summary>
    private static async Task<(List<(string FullPath, string RelativePath)> Files, Dictionary<string, (long Length, string Sha256)> Hashes, string Hash16)> HashDirectoryAsync(string fullSource)
    {
        var rawFiles = new List<(string FullPath, string RelativePath)>();
        foreach (var file in Directory.EnumerateFiles(fullSource, "*", SearchOption.AllDirectories))
        {
            var rel = Path.GetRelativePath(fullSource, file).Replace('\\', '/');
            if (string.Equals(rel, CompleteMarker, StringComparison.OrdinalIgnoreCase)) continue;
            rawFiles.Add((file, rel));
        }

        var itemsBag = new ConcurrentBag<(string RelativePath, long Length, string Sha256)>();
        await Parallel.ForEachAsync(rawFiles, HashingOptions, async (entry, ct) =>
        {
            var info = new FileInfo(entry.FullPath);
            await using var stream = new FileStream(entry.FullPath, FileMode.Open, FileAccess.Read, FileShare.Read, 65536, useAsync: true);
            var hash = Convert.ToHexStringLower(await SHA256.HashDataAsync(stream, ct));
            itemsBag.Add((entry.RelativePath, info.Length, hash));
        });

        var items = itemsBag.ToList();
        var fileHashes = new Dictionary<string, (long Length, string Sha256)>(items.Count, StringComparer.OrdinalIgnoreCase);
        foreach (var (rel, len, sha) in items)
            fileHashes[rel] = (len, sha);

        return (rawFiles, fileHashes, ComputeTreeHash(items));
    }

    public static async Task AddReferenceAsync(string storeKey, string resolvedGame) =>
        await AddReferencesAsync([storeKey], resolvedGame);

    public static async Task AddReferencesAsync(IEnumerable<string> storeKeys, string resolvedGame)
    {
        var keys = storeKeys.Where(k => !string.IsNullOrWhiteSpace(k)).Distinct(StringComparer.OrdinalIgnoreCase).ToList();
        if (keys.Count == 0) return;
        var gameKey = NormalizeGameKey(resolvedGame);
        using var _ = await AcquireLockAsync();
        var refs = LoadRefs();
        var changed = false;
        foreach (var storeKey in keys)
        {
            if (!refs.TryGetValue(storeKey, out var list))
            {
                refs[storeKey] = list = [];
                changed = true;
            }
            if (!list.Any(g => string.Equals(g, gameKey, StringComparison.OrdinalIgnoreCase)))
            {
                list.Add(gameKey);
                changed = true;
            }
        }
        if (changed) SaveRefs(refs);
    }

    public static async Task RemoveReferenceAndMaybePruneAsync(string storeKey, string resolvedGame)
    {
        if (string.IsNullOrWhiteSpace(storeKey)) return;
        var gameKey = NormalizeGameKey(resolvedGame);
        using var _ = await AcquireLockAsync();
        var refs = LoadRefs();
        if (refs.TryGetValue(storeKey, out var list))
        {
            list.RemoveAll(g => string.Equals(g, gameKey, StringComparison.OrdinalIgnoreCase));
            if (list.Count == 0)
            {
                refs.Remove(storeKey);
                TryDeleteStoreEntry(storeKey);
            }
            SaveRefs(refs);
        }
    }

    /// <summary>Delete any of <paramref name="candidateFilePaths"/> inside the shared V3 cache
    /// whose <c>&lt;hash16&gt;</c> slot is no longer referenced by any live game's manifest.</summary>
    public static async Task PruneUnreferencedCachePathsAsync(IEnumerable<string> candidateFilePaths, string currentGame)
    {
        var cacheRoot = TempestPathUtility.GetGlobalV3CacheDirectory();
        if (!Directory.Exists(cacheRoot)) return;
        var cachePrefix = Path.EndsInDirectorySeparator(cacheRoot) ? cacheRoot : cacheRoot + Path.DirectorySeparatorChar;

        var candidates = candidateFilePaths
            .Select(Path.GetFullPath)
            .Where(p => p.StartsWith(cachePrefix, StringComparison.OrdinalIgnoreCase))
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .ToList();
        if (candidates.Count == 0) return;

        using var _ = await AcquireLockAsync();
        var refs = LoadRefs();
        var liveGames = refs.Values
            .SelectMany(list => list)
            .Append(NormalizeGameKey(currentGame))
            .Where(Directory.Exists)
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .ToList();
        var activeTargets = CollectActiveManifestTargets(liveGames);

        foreach (var path in candidates)
        {
            if (activeTargets.Contains(path)) continue;
            TryDeleteCacheSlotForFile(path, cacheRoot);
        }
    }

    /// <summary>Remove unreferenced store entries (and entries whose referencing game folders no longer exist),
    /// plus unreferenced V3 resolved cache slots.</summary>
    public static async Task<ModStorePruneResult> PruneAsync()
    {
        var root = TempestPathUtility.GetGlobalModStoreDirectory();
        var cacheRoot = TempestPathUtility.GetGlobalV3CacheDirectory();
        if (!Directory.Exists(root) && !Directory.Exists(cacheRoot))
        {
            return new ModStorePruneResult
            {
                Success = true,
                RemovedCount = 0,
                StoreDirectory = root,
                Message = "Mod store is empty."
            };
        }

        using var _ = await AcquireLockAsync();
        var refs = LoadRefs();
        var activeKeys = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var liveGames = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var refsChanged = false;

        foreach (var (key, games) in refs.ToList())
        {
            var removed = games.RemoveAll(g => !Directory.Exists(g));
            if (removed > 0) refsChanged = true;
            if (games.Count == 0)
            {
                refs.Remove(key);
                refsChanged = true;
            }
            else
            {
                activeKeys.Add(key);
                foreach (var g in games) liveGames.Add(g);
            }
        }

        var pruned = 0;
        if (Directory.Exists(root))
        {
            foreach (var modIdDir in Directory.EnumerateDirectories(root))
            {
                var modId = Path.GetFileName(modIdDir);
                if (modId.StartsWith('.')) continue;
                foreach (var hashDir in Directory.EnumerateDirectories(modIdDir))
                {
                    var hash = Path.GetFileName(hashDir);
                    var key = $"{modId}/{hash}";
                    if (!activeKeys.Contains(key))
                    {
                        try
                        {
                            Directory.Delete(hashDir, recursive: true);
                            pruned++;
                        }
                        catch { }
                    }
                }
                try
                {
                    if (!Directory.EnumerateFileSystemEntries(modIdDir).Any())
                        Directory.Delete(modIdDir);
                }
                catch { }
            }
        }

        if (Directory.Exists(cacheRoot))
        {
            var activeTargets = CollectActiveManifestTargets(liveGames);
            var activeSlotDirs = activeTargets
                .Select(Path.GetDirectoryName)
                .Where(d => !string.IsNullOrEmpty(d))
                .ToHashSet(StringComparer.OrdinalIgnoreCase);

            foreach (var shardDir in Directory.EnumerateDirectories(cacheRoot))
            {
                if (Path.GetFileName(shardDir).StartsWith('.')) continue;
                foreach (var slotDir in Directory.EnumerateDirectories(shardDir))
                {
                    var fullSlot = Path.TrimEndingDirectorySeparator(Path.GetFullPath(slotDir));
                    if (!activeSlotDirs.Contains(fullSlot))
                    {
                        try
                        {
                            Directory.Delete(slotDir, recursive: true);
                            pruned++;
                        }
                        catch { }
                    }
                }
                try
                {
                    if (!Directory.EnumerateFileSystemEntries(shardDir).Any())
                        Directory.Delete(shardDir);
                }
                catch { }
            }
        }

        if (refsChanged) SaveRefs(refs);

        return new ModStorePruneResult
        {
            Success = true,
            RemovedCount = pruned,
            StoreDirectory = root,
            Message = pruned == 0
                ? "No unused mod store entries found."
                : $"Pruned {pruned} unused mod store {(pruned == 1 ? "entry" : "entries")}."
        };
    }

    private static HashSet<string> CollectActiveManifestTargets(IEnumerable<string> games)
    {
        var active = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var game in games)
        {
            foreach (var target in V3Resolver.ReadManifestTargets(game).Values)
                active.Add(Path.GetFullPath(target));
        }
        return active;
    }

    private static void TryDeleteCacheSlotForFile(string filePath, string cacheRoot)
    {
        try
        {
            var slotDir = Path.GetDirectoryName(Path.GetFullPath(filePath));
            var rootFull = Path.TrimEndingDirectorySeparator(Path.GetFullPath(cacheRoot));
            if (string.IsNullOrEmpty(slotDir)) return;
            var shardDir = Path.GetDirectoryName(slotDir);
            if (string.IsNullOrEmpty(shardDir)) return;
            if (!string.Equals(Path.GetDirectoryName(shardDir), rootFull, StringComparison.OrdinalIgnoreCase)) return;
            if (Directory.Exists(slotDir))
                Directory.Delete(slotDir, recursive: true);
            if (Directory.Exists(shardDir) && !Directory.EnumerateFileSystemEntries(shardDir).Any())
                Directory.Delete(shardDir);
        }
        catch { }
    }

    private static void TryDeleteStoreEntry(string storeKey)
    {
        try
        {
            var dir = TempestPathUtility.GetStoreModDirectory(storeKey);
            if (Directory.Exists(dir)) Directory.Delete(dir, recursive: true);
            var parent = Path.GetDirectoryName(dir);
            if (parent != null && Directory.Exists(parent) && !Directory.EnumerateFileSystemEntries(parent).Any())
                Directory.Delete(parent);
        }
        catch { }
    }

    private static void MoveIntoPlace(string staging, string dest)
    {
        var parent = Path.GetDirectoryName(dest)!;
        Directory.CreateDirectory(parent);
        if (Directory.Exists(dest))
        {
            if (File.Exists(Path.Combine(dest, CompleteMarker))) return;
            Directory.Delete(dest, recursive: true);
        }
        Directory.Move(staging, dest);
    }

    private static Dictionary<string, List<string>> LoadRefs()
    {
        try
        {
            if (!File.Exists(RefsPath)) return new Dictionary<string, List<string>>(StringComparer.OrdinalIgnoreCase);
            var data = JsonSerializer.Deserialize(File.ReadAllText(RefsPath), ModStoreJsonContext.Default.DictionaryStringListString);
            return data == null
                ? new Dictionary<string, List<string>>(StringComparer.OrdinalIgnoreCase)
                : new Dictionary<string, List<string>>(data, StringComparer.OrdinalIgnoreCase);
        }
        catch
        {
            return new Dictionary<string, List<string>>(StringComparer.OrdinalIgnoreCase);
        }
    }

    private static void SaveRefs(Dictionary<string, List<string>> refs)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(RefsPath)!);
        var json = JsonSerializer.Serialize(refs, ModStoreJsonContext.Default.DictionaryStringListString);
        ModCommands.WriteAtomic(RefsPath, json);
    }

    private static string NormalizeGameKey(string resolvedGame) =>
        Path.TrimEndingDirectorySeparator(Path.GetFullPath(resolvedGame));

    private static string SanitizeModId(string modId)
    {
        if (string.IsNullOrWhiteSpace(modId) || modId is "." or ".." || modId.IndexOfAny(['/', '\\', ':']) >= 0 || modId.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0)
            throw new Exception($"Invalid mod id '{modId}'.");
        return modId;
    }

    private static string ResolveUnder(string root, string relativePath)
    {
        var fullRoot = Path.GetFullPath(root);
        var full = Path.GetFullPath(Path.Combine(fullRoot, relativePath));
        var prefix = Path.EndsInDirectorySeparator(fullRoot) ? fullRoot : fullRoot + Path.DirectorySeparatorChar;
        if (!full.StartsWith(prefix, StringComparison.Ordinal))
            throw new Exception($"'{relativePath}' points outside of '{fullRoot}'.");
        return full;
    }
}

[JsonSerializable(typeof(Dictionary<string, List<string>>))]
internal partial class ModStoreJsonContext : JsonSerializerContext
{
}
