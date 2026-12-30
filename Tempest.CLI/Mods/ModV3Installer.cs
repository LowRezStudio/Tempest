using System.IO.Compression;
using System.Security.Cryptography;
using System.Text;

namespace Tempest.CLI.Mods;

/// <summary>
/// V3 mod installer: extracts mod payloads into the shared mod store
/// (<see cref="ModStore"/>) and records metadata with <c>Loader = "V3"</c>.
/// Never modifies any file in the game folder and creates no <c>.tempest/v2/</c> backups.
/// </summary>
public class ModV3Installer : IModInstaller
{
    private static string NormalizeEntryPath(string fullName) => fullName.Replace('\\', '/');

    private static async Task<string> ReadEntryAsync(ZipArchiveEntry entry)
    {
        using var reader = new StreamReader(await entry.OpenAsync(), Encoding.UTF8);
        return await reader.ReadToEndAsync();
    }

    private static void ValidateLayout(ZipArchive archive, string resolvedGame, string modId)
    {
        if (modId is "." or ".." || modId.IndexOfAny(['/', '\\', ':']) >= 0 || modId.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0)
            throw new Exception($"Invalid mod id '{modId}'.");

        var tempestDir = Path.GetFullPath(Path.Combine(resolvedGame, ".tempest"));
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var entry in archive.Entries)
        {
            if (ModV2Installer.IsDirectoryEntry(entry)) continue;
            var relativePath = GamePath.CanonicalEntry(resolvedGame, NormalizeEntryPath(entry.FullName));
            if (!seen.Add(relativePath))
                throw new Exception($"Mod contains '{relativePath}' more than once.");

            if (relativePath.StartsWith("files/", StringComparison.OrdinalIgnoreCase))
            {
                var dest = ResolveUnder(resolvedGame, relativePath["files/".Length..]);
                if (IsSameOrBelow(dest, tempestDir, StringComparison.OrdinalIgnoreCase))
                    throw new Exception($"'{relativePath}' would write into the game's .tempest folder.");
            }
            else if (relativePath.StartsWith("deltas/", StringComparison.OrdinalIgnoreCase))
            {
                if (DeltaResolver.TargetOf(relativePath) is { } target)
                {
                    var dest = ResolveUnder(resolvedGame, target);
                    if (IsSameOrBelow(dest, tempestDir, StringComparison.OrdinalIgnoreCase))
                        throw new Exception($"'{relativePath}' would change a file in the game's .tempest folder.");
                }
                else if (relativePath.EndsWith(".json", StringComparison.OrdinalIgnoreCase))
                {
                    var dest = ResolveUnder(resolvedGame, relativePath["deltas/".Length..]);
                    if (IsSameOrBelow(dest, tempestDir, StringComparison.OrdinalIgnoreCase))
                        throw new Exception($"'{relativePath}' would change a file in the game's .tempest folder.");
                }
                else
                {
                    throw new Exception($"'{relativePath}' is not a supported delta (expected .tdelta or .json).");
                }
            }
            else
            {
                // Ensure no path traversal inside the mod store directory.
                var segments = relativePath.Split('/', StringSplitOptions.RemoveEmptyEntries);
                if (segments.Any(s => s is "..") || Path.IsPathRooted(relativePath))
                    throw new Exception($"'{relativePath}' escapes the mod directory.");
            }
        }
    }

    private static string ResolveUnder(string root, string relativePath)
    {
        var fullRoot = Path.GetFullPath(root);
        var full = Path.GetFullPath(Path.Combine(fullRoot, relativePath));
        if (!IsSameOrBelow(full, fullRoot, StringComparison.Ordinal))
            throw new Exception($"'{relativePath}' points outside of '{fullRoot}'.");
        return full;
    }

    private static bool IsSameOrBelow(string path, string root, StringComparison comparison) =>
        path.Equals(root, comparison) ||
        path.StartsWith(Path.EndsInDirectorySeparator(root) ? root : root + Path.DirectorySeparatorChar, comparison);

    private static async Task<List<string>> FindCodeAsync(ZipArchive archive)
    {
        var found = new List<string>();
        var header = new byte[2];
        foreach (var entry in archive.Entries)
        {
            if (ModV2Installer.IsDirectoryEntry(entry)) continue;
            var path = NormalizeEntryPath(entry.FullName);
            if (path.EndsWith(".lua", StringComparison.OrdinalIgnoreCase) && !path.EndsWith(".d.lua", StringComparison.OrdinalIgnoreCase))
            {
                found.Add(path);
                continue;
            }
            await using var stream = await entry.OpenAsync();
            if (await stream.ReadAtLeastAsync(header, 2, throwOnEndOfStream: false) == 2 && header is [(byte)'M', (byte)'Z'])
                found.Add(path);
        }
        return found;
    }

    public Task<ModInstallResult> InstallAsync(string gamePath, string modFilePath, bool replace, bool allowUntrusted, ModLock modLock) =>
        InstallAsync(gamePath, modFilePath, replace, allowUntrusted, modLock, ignoreTempestVersion: false);

    public async Task<ModInstallResult> InstallAsync(
        string gamePath,
        string modFilePath,
        bool replace,
        bool allowUntrusted,
        ModLock modLock,
        bool ignoreTempestVersion,
        bool defer = false,
        string? priority = null)
    {
        var resolvedGame = GameFolderResolver.Resolve(gamePath);

        try
        {
            await using var fileStream = File.OpenRead(modFilePath);
            await using var archive = new ZipArchive(fileStream, ZipArchiveMode.Read);

            var manifestEntry = archive.GetEntry("manifest.toml")
                ?? throw new Exception("Mod does not contain manifest.toml");
            var manifestContent = await ReadEntryAsync(manifestEntry);
            var manifest = ModV2Installer.ParseManifest(manifestContent);
            if (string.IsNullOrEmpty(manifest.Id))
                throw new Exception("manifest.toml does not contain a valid mod id");

            var modId = manifest.Id;
            ValidateLayout(archive, resolvedGame, modId);
            if (manifest.InvalidDependencies.Count > 0)
                throw new Exception($"manifest.toml: invalid dependencies {string.Join(", ", manifest.InvalidDependencies.Select(d => $"\"{d}\""))}");
            if (manifest.InvalidRelations.Count > 0)
                throw new Exception($"manifest.toml: invalid {string.Join(", ", manifest.InvalidRelations)}");

            var tempestRequired = ModDependencies.UnmetTempestRequirement(manifest.Dependencies, ModDependencies.TempestVersion);
            if (tempestRequired != null && !ignoreTempestVersion)
            {
                return new ModInstallResult
                {
                    Success = false,
                    TempestRequired = tempestRequired,
                    Message = $"'{manifest.Name}' needs Tempest {tempestRequired}; this is Tempest {ModDependencies.TempestVersion}. Update Tempest, or pass --ignore-tempest-version.",
                };
            }

            // Code signature / trust gate (same policy as V2).
            var code = await FindCodeAsync(archive);
            var trust = code.Count > 0 ? await TrustStore.LoadAsync(resolvedGame) : null;
            var checksumsEntry = archive.GetEntry(ModSigning.ChecksumsName);
            var checksumsContent = checksumsEntry != null ? await ReadEntryAsync(checksumsEntry) : null;
            var verification = new ModSigning.Verification(ModSigning.Trust.Unsigned, null, null);
            if (checksumsContent != null && trust != null)
            {
                var asc = archive.GetEntry(ModSigning.SignatureName) is { } ascEntry ? await ReadEntryAsync(ascEntry) : null;
                var signerKey = archive.GetEntry(ModSigning.SignerKeyName) is { } keyEntry ? await ReadEntryAsync(keyEntry) : null;
                verification = ModSigning.Verify(checksumsContent, asc, signerKey, trust);
            }

            if (trust != null && !(verification.Trust == ModSigning.Trust.Trusted || verification.Trust == ModSigning.Trust.Untrusted && allowUntrusted))
            {
                var contents = $"'{manifest.Name}' contains code ({string.Join(", ", code.Take(3))}{(code.Count > 3 ? ", ..." : "")})";
                var keyListNote = trust.OfflineReason == null ? "" : " The key lists could not be reached, so only the built-in keys are trusted for now.";
                return new ModInstallResult
                {
                    Success = false,
                    Unverified = verification.Trust == ModSigning.Trust.Untrusted,
                    Signer = verification.Trust == ModSigning.Trust.Untrusted ? verification.Signer : null,
                    KeyListOffline = trust.OfflineReason != null,
                    Message = verification.Trust switch
                    {
                        ModSigning.Trust.Untrusted => $"{contents} signed by {verification.Signer}, which is not a trusted key. It could be harmful; pass --allow-untrusted to install it anyway.{keyListNote}",
                        ModSigning.Trust.Revoked => $"{contents} signed by {verification.Signer}, a key that has been revoked.",
                        ModSigning.Trust.Invalid => $"{contents} and an invalid signature: {verification.Problem}.",
                        _ => $"{contents} but is not signed. Mods with DLLs or Lua scripts must be signed (tempest mod sign).",
                    }
                };
            }

            // Collect non-mergeable whole-file targets and delta keys for conflict checking.
            var newRelativeFiles = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            var newRelativeFilesList = new List<string>();
            var allGameFiles = new List<string>();
            var newDeltas = new Dictionary<string, HashSet<string>>(StringComparer.OrdinalIgnoreCase);
            var newDeltaEntries = new Dictionary<string, ZipArchiveEntry>(StringComparer.OrdinalIgnoreCase);
            var allDeltaTargets = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

            foreach (var entry in archive.Entries)
            {
                if (ModV2Installer.IsDirectoryEntry(entry)) continue;
                var rel = GamePath.CanonicalEntry(resolvedGame, NormalizeEntryPath(entry.FullName));
                var classified = V3Resolver.ClassifyEntry(rel);
                if (classified == null) continue;
                var (kind, target) = classified.Value;
                var normalized = target.Replace('\\', '/');
                if (kind == "file")
                {
                    allGameFiles.Add(ResolveUnder(resolvedGame, normalized));
                    if (newRelativeFiles.Add(normalized))
                        newRelativeFilesList.Add(normalized);
                }
                else if (kind is "ini" or "loc")
                {
                    allGameFiles.Add(ResolveUnder(resolvedGame, normalized));
                }
                else if (kind == "json-patch")
                {
                    allDeltaTargets.Add(normalized);
                }
                else if (kind == "delta")
                {
                    allDeltaTargets.Add(normalized);
                    List<string> keys;
                    try
                    {
                        await using var stream = await entry.OpenAsync();
                        using var buffer = new MemoryStream();
                        await stream.CopyToAsync(buffer);
                        buffer.Position = 0;
                        keys = DeltaResolver.Keys(buffer);
                    }
                    catch (Exception ex)
                    {
                        throw new Exception($"'{entry.FullName}' is not a readable delta: {ex.Message}");
                    }
                    if (!newDeltas.TryGetValue(normalized, out var set))
                        newDeltas[normalized] = set = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
                    set.UnionWith(keys);
                    newDeltaEntries[normalized] = entry;
                }
            }

            var expectedChecksums = checksumsContent != null ? ParseChecksumMap(checksumsContent) : null;

            await modLock.EnterAsync();
            var metadataMods = ModCommands.LoadMetadata(gamePath);
            var existingSameId = metadataMods.FirstOrDefault(m => string.Equals(m.Id, modId, StringComparison.OrdinalIgnoreCase));
            if (existingSameId != null && !replace)
            {
                return new ModInstallResult
                {
                    Success = false,
                    Conflict = true,
                    IsModConflict = true,
                    Message = "A mod with this ID is already installed.",
                    ConflictingMods =
                    [
                        new ModConflictInfo
                        {
                            ModId = existingSameId.Id,
                            ModName = existingSameId.Name,
                            ModVersion = existingSameId.Version,
                            ConflictingFiles = newRelativeFilesList,
                            IsSameMod = true,
                        }
                    ],
                    NewModName = manifest.Name,
                };
            }

            var conflicts = new List<ModConflictInfo>();
            foreach (var existingMod in metadataMods)
            {
                if (string.Equals(existingMod.Id, modId, StringComparison.OrdinalIgnoreCase)) continue;
                var overlapping = new List<string>();
                foreach (var ownedFile in existingMod.OwnedFiles)
                {
                    if (V3Resolver.IsMergeableExtension(ownedFile)) continue;
                    string relativeExisting;
                    try { relativeExisting = Path.GetRelativePath(resolvedGame, ownedFile).Replace('\\', '/'); }
                    catch { continue; }
                    if (newRelativeFiles.Contains(relativeExisting))
                        overlapping.Add(relativeExisting);
                }

                var existingDir = TempestPathUtility.GetModDirectory(resolvedGame, existingMod);
                foreach (var deltaFile in existingMod.DeltaFiles)
                {
                    string relativeExisting;
                    try { relativeExisting = Path.GetRelativePath(resolvedGame, deltaFile).Replace('\\', '/'); }
                    catch { continue; }
                    if (!newDeltas.TryGetValue(relativeExisting, out var newKeys)) continue;
                    var existingDelta = GamePath.Resolve(existingDir, $"deltas/{relativeExisting}.tdelta");
                    if (!File.Exists(existingDelta)) continue;
                    List<string> existingKeys;
                    try
                    {
                        await using var stream = File.OpenRead(existingDelta);
                        existingKeys = DeltaResolver.Keys(stream);
                    }
                    catch { continue; }
                    var shared = existingKeys.Where(newKeys.Contains).ToList();
                    if (shared.Count > 0 && IsUnrealPackagePath(relativeExisting) && newDeltaEntries.TryGetValue(relativeExisting, out var newEntry))
                    {
                        var tmp = Path.Combine(Path.GetTempPath(), $"tempest-v3-check-{Environment.ProcessId}-{Guid.NewGuid():N}.tdelta");
                        try
                        {
                            await using (var src = await newEntry.OpenAsync())
                            await using (var dst = File.Create(tmp))
                                await src.CopyToAsync(dst);
                            var real = await DeltaResolver.ConflictsAsync(resolvedGame, relativeExisting, existingDelta, tmp);
                            if (real != null) shared = shared.Where(real.Contains).ToList();
                        }
                        finally
                        {
                            try { File.Delete(tmp); } catch { }
                        }
                    }
                    foreach (var key in shared.Order(StringComparer.OrdinalIgnoreCase))
                        overlapping.Add($"{relativeExisting}: {key}");
                }

                if (overlapping.Count > 0)
                {
                    conflicts.Add(new ModConflictInfo
                    {
                        ModId = existingMod.Id,
                        ModName = existingMod.Name,
                        ModVersion = existingMod.Version,
                        ConflictingFiles = overlapping,
                    });
                }
            }

            foreach (var other in ModIncompatibility.Find(modId, manifest.Version, manifest.Incompatible, metadataMods))
            {
                var known = conflicts.FirstOrDefault(c => string.Equals(c.ModId, other.Id, StringComparison.OrdinalIgnoreCase));
                if (known != null) known.Incompatible = true;
                else conflicts.Add(new ModConflictInfo { ModId = other.Id, ModName = other.Name, ModVersion = other.Version, Incompatible = true });
            }

            var hasIncompatible = conflicts.Any(c => c.Incompatible);
            var resolveByPriority = conflicts.Count > 0 && !hasIncompatible &&
                (string.Equals(priority, "above", StringComparison.OrdinalIgnoreCase) ||
                 string.Equals(priority, "below", StringComparison.OrdinalIgnoreCase));

            if (conflicts.Count > 0 && !replace && !resolveByPriority)
            {
                var names = string.Join(", ", conflicts.Select(c => $"'{c.ModName}'"));
                var files = string.Join(", ", conflicts.SelectMany(c => c.ConflictingFiles).Distinct(StringComparer.OrdinalIgnoreCase));
                return new ModInstallResult
                {
                    Success = false,
                    Conflict = true,
                    IsModConflict = true,
                    SupportsPriority = !hasIncompatible,
                    Message = conflicts.All(c => c.Incompatible)
                        ? $"Mod '{manifest.Name}' is incompatible with {names}."
                        : $"Mod '{manifest.Name}' conflicts with {names} (overlapping files: {files}).",
                    ConflictingMods = conflicts,
                    NewModName = manifest.Name,
                };
            }

            if (defer)
            {
                return new ModInstallResult
                {
                    Success = false,
                    Deferred = true,
                    HotReloadable = false,
                    Message = $"'{manifest.Name}' can be installed; nothing was written (--defer).",
                };
            }

            // Close the initial read handle before spawning parallel readers on the archive.
            await archive.DisposeAsync();
            await fileStream.DisposeAsync();

            // Extract + hash + verify CHECKSUMS in a single parallel streaming pass, concurrently
            // with hashing the .tempest package itself. Nothing in mods.json is mutated until both succeed.
            var storeTask = ModStore.EnsureFromFileAsync(
                modFilePath,
                modId,
                expectedChecksums,
                progress: (fraction, what) =>
                    Console.Error.WriteLine(string.Create(System.Globalization.CultureInfo.InvariantCulture, $"[progress] {Math.Floor(fraction * 100)}% {what}")));
            var packageHashTask = HashFileAsync(modFilePath);
            await Task.WhenAll(storeTask, packageHashTask);
            var stored = await storeTask;
            var packageHash = await packageHashTask;

            DateTime? installedAt = null;
            int? loadOrder = null;
            if (existingSameId != null)
            {
                installedAt = existingSameId.InstalledAt;
                loadOrder = existingSameId.LoadOrder;
                // The same package again shares the store entry; removing the old record would delete it.
                if (!existingSameId.IsV3 || !string.Equals(existingSameId.StoreKey, stored.StoreKey, StringComparison.OrdinalIgnoreCase))
                    await ModCommands.CreateInstaller(existingSameId).RemoveAsync(gamePath, existingSameId);
                metadataMods.Remove(existingSameId);
            }
            if (conflicts.Count > 0 && replace && !resolveByPriority)
            {
                foreach (var c in conflicts)
                {
                    var toRemove = metadataMods.FirstOrDefault(m => string.Equals(m.Id, c.ModId, StringComparison.OrdinalIgnoreCase));
                    if (toRemove != null)
                    {
                        await ModCommands.CreateInstaller(toRemove).RemoveAsync(gamePath, toRemove);
                        metadataMods.Remove(toRemove);
                    }
                }
            }
            if (resolveByPriority)
            {
                var display = ModCommands.OrderForDisplay(metadataMods);
                for (var i = 0; i < display.Count; i++)
                    display[i].LoadOrder = i;
                var conflictIds = conflicts.Select(c => c.ModId).ToHashSet(StringComparer.OrdinalIgnoreCase);
                var conflictIndices = display
                    .Select((m, idx) => (m, idx))
                    .Where(x => conflictIds.Contains(x.m.Id))
                    .Select(x => x.idx)
                    .ToList();
                var insertAt = string.Equals(priority, "above", StringComparison.OrdinalIgnoreCase)
                    ? conflictIndices.Min()
                    : conflictIndices.Max() + 1;
                foreach (var m in display)
                {
                    if (m.LoadOrder >= insertAt)
                        m.LoadOrder = m.LoadOrder.Value + 1;
                }
                loadOrder = insertAt;
                metadataMods = display;
            }
            else if (!loadOrder.HasValue)
            {
                var display = ModCommands.OrderForDisplay(metadataMods);
                for (var i = 0; i < display.Count; i++)
                    display[i].LoadOrder = i;
                loadOrder = display.Count;
                metadataMods = display;
            }
            ModCommands.SaveMetadata(gamePath, metadataMods);
            await ModStore.AddReferenceAsync(stored.StoreKey, resolvedGame);

            var authorString = string.Join(", ", manifest.Authors.Select(a => a.Name));
            if (string.IsNullOrEmpty(authorString)) authorString = "Unknown";

            var ownedFiles = allGameFiles
                .Where(f => !V3Resolver.IsMergeableExtension(f))
                .Distinct(StringComparer.OrdinalIgnoreCase)
                .ToList();
            var deltaFiles = allDeltaTargets
                .Select(t => ResolveUnder(resolvedGame, t))
                .Order(StringComparer.OrdinalIgnoreCase)
                .ToList();

            var modRecord = new ModRecord
            {
                Id = modId,
                Name = manifest.Name,
                Author = authorString,
                Authors = manifest.Authors,
                Version = string.IsNullOrEmpty(manifest.Version) ? "1.0.0" : manifest.Version,
                Enabled = true,
                Kind = "V2",
                Loader = "V3",
                StoreKey = stored.StoreKey,
                StorePath = stored.StoreDir,
                OriginalPath = modFilePath,
                InstalledFiles = allGameFiles.Distinct(StringComparer.OrdinalIgnoreCase).ToList(),
                OwnedFiles = ownedFiles,
                DeltaFiles = deltaFiles,
                MetadataVersion = ModRecord.CurrentMetadataVersion,
                Readme = manifest.Readme,
                Signer = verification.Key == null ? "" : ModSigning.Fingerprint(verification.Key),
                Verified = true,
                ManifestHash = checksumsContent == null ? "" : Convert.ToHexStringLower(SHA256.HashData(Encoding.UTF8.GetBytes(checksumsContent))),
                PackageHash = packageHash,
                Dependencies = manifest.Dependencies,
                Side = manifest.Side,
                Incompatible = manifest.Incompatible,
                Deprecated = manifest.Deprecated,
                InstalledAt = installedAt ?? DateTime.UtcNow,
                LoadOrder = loadOrder,
            };

            var missing = ModDependencies.Missing(manifest.Dependencies, metadataMods);
            return new ModInstallResult
            {
                Success = true,
                Message = missing.Count == 0
                    ? (stored.Reused ? "Mod installed (reused from shared store)" : "Mod installed successfully")
                    : $"Mod installed successfully; it needs {string.Join(", ", missing)}, which is not installed and enabled.",
                Mod = modRecord,
                MissingDependencies = missing.Count == 0 ? null : missing,
            };
        }
        catch (Exception ex)
        {
            return new ModInstallResult
            {
                Success = false,
                Message = $"Failed to install V3 mod: {ex.Message}",
            };
        }
    }

    public async Task RemoveAsync(string gamePath, ModRecord mod)
    {
        var resolvedGame = GameFolderResolver.Resolve(gamePath);
        if (!string.IsNullOrEmpty(mod.StoreKey))
            await ModStore.RemoveReferenceAndMaybePruneAsync(mod.StoreKey, resolvedGame);
    }

    public Task DisableAsync(string gamePath, ModRecord mod)
    {
        // V3 never modifies game files; the caller re-resolves the manifest without this mod.
        return Task.CompletedTask;
    }

    public Task EnableAsync(string gamePath, ModRecord mod)
    {
        var resolvedGame = GameFolderResolver.Resolve(gamePath);
        var storeDir = TempestPathUtility.GetModDirectory(resolvedGame, mod);
        if (!Directory.Exists(storeDir))
            throw new DirectoryNotFoundException($"Shared store directory not found for '{mod.Id}' ({storeDir}). Reinstall the mod.");
        return Task.CompletedTask;
    }

    private static bool IsUnrealPackagePath(string path) =>
        path.EndsWith(".upk", StringComparison.OrdinalIgnoreCase) ||
        path.EndsWith(".u", StringComparison.OrdinalIgnoreCase) ||
        path.EndsWith(".umap", StringComparison.OrdinalIgnoreCase);

    private static Dictionary<string, string> ParseChecksumMap(string checksumsContent) =>
        checksumsContent
            .Split(["\r\n", "\r", "\n"], StringSplitOptions.RemoveEmptyEntries)
            .Select(line => line.Split(' ', StringSplitOptions.RemoveEmptyEntries))
            .Where(parts => parts.Length >= 2)
            .ToDictionary(
                parts => string.Join(" ", parts.Skip(1)).TrimStart('*').Trim().Replace('\\', '/'),
                parts => parts[0].Trim().ToLowerInvariant(),
                StringComparer.OrdinalIgnoreCase);

    private static async Task<string> HashFileAsync(string path)
    {
        await using var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read, 256 * 1024, FileOptions.SequentialScan | FileOptions.Asynchronous);
        return Convert.ToHexStringLower(await SHA256.HashDataAsync(stream));
    }
}
