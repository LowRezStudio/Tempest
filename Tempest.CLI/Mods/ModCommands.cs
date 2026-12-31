using System.Diagnostics;
using System.IO.Compression;
using System.Linq;
using System.Text.Json;
using ConsoleAppFramework;
using Org.BouncyCastle.Bcpg.OpenPgp;
using Tempest.CLI.Extensions;

namespace Tempest.CLI.Mods;

internal class ModCommands
{
    internal static string GetMetadataPath(string gamePath)
    {
        var metadataDir = TempestPathUtility.GetLocalModsDirectory(GameInstances.ModsRoot(gamePath));
        Directory.CreateDirectory(metadataDir);
        return Path.Combine(metadataDir, "mods.json");
    }

    /// <summary>Whether a Tempest with a newer <see cref="ModRecord.CurrentMetadataVersion"/> wrote the game's mods.json.</summary>
    internal static bool IsNewerFormat(string gamePath)
    {
        var path = GetMetadataPath(gamePath);
        if (!File.Exists(path)) return false;
        try
        {
            using var doc = JsonDocument.Parse(File.ReadAllText(path));
            return doc.RootElement.ValueKind == JsonValueKind.Array && doc.RootElement.EnumerateArray().Any(mod =>
                mod.ValueKind == JsonValueKind.Object
                && mod.TryGetProperty(nameof(ModRecord.MetadataVersion), out var version)
                && version.TryGetInt32(out var number)
                && number > ModRecord.CurrentMetadataVersion);
        }
        catch (JsonException)
        {
            return false; // LoadMetadata reports it
        }
    }

    internal static List<ModRecord> LoadMetadata(string gamePath)
    {
        var path = GetMetadataPath(gamePath);
        if (!File.Exists(path)) return [];
        try
        {
            var json = File.ReadAllText(path);
            var mods = JsonSerializer.Deserialize(json, ModSourceGenerationContext.Default.ListModRecord) ?? [];
            // Records from before InstalledAt were appended as they were installed, so their place
            // in the file stands in for the date (and stays before every dated one).
            for (var i = 0; i < mods.Count; i++)
                mods[i].InstalledAt ??= DateTime.UnixEpoch.AddSeconds(i);
            mods = OrderForDisplay(mods);
            var resolvedGame = GameFolderResolver.Resolve(gamePath);
            foreach (var mod in mods)
            {
                for (var i = 0; i < mod.InstalledFiles.Count; i++)
                {
                    var file = mod.InstalledFiles[i];
                    if (!Path.IsPathRooted(file))
                    {
                        mod.InstalledFiles[i] = Path.GetFullPath(Path.Combine(resolvedGame, file));
                    }
                }

                // Migration: initialize OwnedFiles from InstalledFiles for older mods (MetadataVersion < 2)
                // Only for non-INI files (INI files use per-mod ini-backup with merge semantics)
                // Only run once for mods that predate the ownership system (MetadataVersion < 2)
                if (mod.MetadataVersion < 2 && mod.OwnedFiles.Count == 0 && mod.InstalledFiles.Count > 0)
                {
                    mod.OwnedFiles = mod.InstalledFiles
                        .Where(f => Path.GetExtension(f).ToLowerInvariant() != ".ini")
                        .ToList();
                    mod.MetadataVersion = 2;
                }

                // Older installs recorded the package's spelling, which can differ from the game
                // folder's (`shootingrange_collision.upk` for `ShootingRange_Collision.upk`): the
                // same file on Windows, a different one on Linux. Read them as the disk spells them.
                CanonicalizeGamePaths(resolvedGame, mod.OwnedFiles);
                CanonicalizeGamePaths(resolvedGame, mod.DeltaFiles);

                if (!string.Equals(mod.Kind, "V2", StringComparison.OrdinalIgnoreCase)) continue;
                
                var modDir = TempestPathUtility.GetModDirectory(resolvedGame, mod);
                if (mod.IsV3) mod.StorePath = modDir;
                if (!Directory.Exists(modDir)) continue;

                mod.LuaFiles = Directory.EnumerateFiles(
                        modDir,
                        "*",
                        new EnumerationOptions
                        {
                            RecurseSubdirectories = true,
                            IgnoreInaccessible = true,
                            AttributesToSkip = FileAttributes.ReparsePoint,
                        })
                    .Where(file => Path.GetExtension(file).Equals(".lua", StringComparison.OrdinalIgnoreCase))
                    .Where(file => !file.EndsWith(".d.lua", StringComparison.OrdinalIgnoreCase))
                    .Select(file => Path.GetRelativePath(modDir, file).Replace('\\', '/'))
                    .Order(StringComparer.OrdinalIgnoreCase)
                    .ToList();
                    
                string? foundReadmeFile = null;
                if (!string.IsNullOrEmpty(mod.Readme) && File.Exists(Path.Combine(modDir, mod.Readme)))
                {
                    foundReadmeFile = mod.Readme;
                }
                else
                {
                    var fallbacks = new[] { "README.md", "readme.md", "README.txt", "readme.txt" };
                    foreach (var fallback in fallbacks)
                    {
                        if (!File.Exists(Path.Combine(modDir, fallback))) continue;
                                
                        foundReadmeFile = fallback;
                        mod.Readme = fallback;
                        break;
                    }
                }

                if (foundReadmeFile == null) continue;
                    
                try
                {
                    mod.ReadmeContent = File.ReadAllText(Path.Combine(modDir, foundReadmeFile));
                }
                catch
                {
                    mod.ReadmeContent = "Error reading readme file.";
                }
            }
            return mods;
        }
        catch (Exception ex)
        {
            throw new IOException($"Could not read mod metadata '{path}': {ex.Message}", ex);
        }
    }

    /// <summary>
    /// Rewrites game file paths of a record in the casing the game folder uses, so lookups work on
    /// a case-sensitive file system, and under the name the game folder was opened by: a record
    /// made through another name of it (a symlink such as <c>~/.steam/root</c>) would otherwise
    /// read as a file outside the game. Paths that are not under the game folder (or cannot be
    /// read) are left as recorded.
    /// </summary>
    internal static void CanonicalizeGamePaths(string resolvedGame, List<string> files)
    {
        string? realGame = null;
        for (var i = 0; i < files.Count; i++)
        {
            try
            {
                var absolute = Path.IsPathRooted(files[i])
                    ? Path.GetFullPath(files[i])
                    : Path.GetFullPath(Path.Combine(resolvedGame, files[i]));
                var relative = Path.GetRelativePath(resolvedGame, absolute);
                if (GamePath.IsOutside(relative))
                {
                    relative = Path.GetRelativePath(realGame ??= GamePath.Real(resolvedGame), GamePath.Real(absolute));
                    if (GamePath.IsOutside(relative)) continue;
                }
                files[i] = Path.Combine(resolvedGame, GamePath.Canonical(resolvedGame, relative));
            }
            catch
            {
                // A path that cannot be read is not one the resolver can use either; keep it.
            }
        }
    }

    /// <summary>True when the instance uses V3 loading with no unmigrated V2 mods remaining.</summary>
    internal static bool IsV3Instance(IReadOnlyList<ModRecord> mods) =>
        mods.Any(m => m.IsV3) && !mods.Any(m => string.Equals(m.Kind, "V2", StringComparison.OrdinalIgnoreCase) && !m.IsV3);

    /// <summary>
    /// Orders mods for display. On V3 instances, top of the list (LoadOrder = 0) has highest
    /// priority; on legacy V1/V2 instances, mods stay in chronological install order.
    /// </summary>
    internal static List<ModRecord> OrderForDisplay(List<ModRecord> mods)
    {
        if (IsV3Instance(mods))
        {
            return mods
                .OrderBy(m => m.LoadOrder ?? int.MaxValue)
                .ThenByDescending(m => m.InstalledAt ?? DateTime.MinValue)
                .ThenBy(m => m.Id, StringComparer.OrdinalIgnoreCase)
                .ToList();
        }
        return mods.OrderBy(m => m.InstalledAt ?? DateTime.MinValue).ToList();
    }

    /// <summary>
    /// Orders enabled V3 mods for manifest resolution: lowest priority applies first,
    /// highest priority (LoadOrder = 0 / top of list) applies last and wins conflicts.
    /// </summary>
    internal static List<ModRecord> OrderForV3Apply(IEnumerable<ModRecord> mods)
    {
        var enabled = mods.Where(m => m.IsV3 && m.Enabled).ToList();
        var display = enabled
            .OrderBy(m => m.LoadOrder ?? int.MaxValue)
            .ThenByDescending(m => m.InstalledAt ?? DateTime.MinValue)
            .ThenBy(m => m.Id, StringComparer.OrdinalIgnoreCase)
            .ToList();
        display.Reverse();
        return display;
    }

    internal static void SaveMetadata(string gamePath, List<ModRecord> mods)
    {
        var path = GetMetadataPath(gamePath);
        var resolvedGame = GameFolderResolver.Resolve(gamePath);
        try
        {
            foreach (var mod in mods)
            {
                for (var i = 0; i < mod.InstalledFiles.Count; i++)
                {
                    var file = mod.InstalledFiles[i];
                    if (Path.IsPathRooted(file))
                    {
                        mod.InstalledFiles[i] = Path.GetRelativePath(resolvedGame, file);
                    }
                }
            }
            var json = JsonSerializer.Serialize(mods, ModSourceGenerationContext.Default.ListModRecord);
            WriteAtomic(path, json);
        }
        finally
        {
            foreach (var mod in mods)
            {
                for (var i = 0; i < mod.InstalledFiles.Count; i++)
                {
                    var file = mod.InstalledFiles[i];
                    if (!Path.IsPathRooted(file))
                    {
                        mod.InstalledFiles[i] = Path.GetFullPath(Path.Combine(resolvedGame, file));
                    }
                }
            }
        }
    }

    internal static void WriteAtomic(string path, string text)
    {
        var temporary = path + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            File.WriteAllText(temporary, text);
            File.Move(temporary, path, overwrite: true);
        }
        finally
        {
            File.Delete(temporary);
        }
    }

    /// <summary>Installs a mod into the game instance</summary>
    /// <param name="path">Path to the game folder or executable</param>
    /// <param name="modFile">Path to the mod file (.upk, .pck)</param>
    /// <param name="replace">Overwrite the mod if it already exists</param>
    /// <param name="allowUntrusted">Install code (DLLs, Lua) signed by a key that is not trusted</param>
    /// <param name="json">Output as JSON</param>
    /// <param name="patch">When modFile is a repository id, pick the newest version compatible with this Paladins patch (e.g. 0.57)</param>
    /// <param name="noDeps">When modFile is a repository id, do not install the dependencies it declares</param>
    /// <param name="ignoreTempestVersion">Install even when the package needs a newer Tempest than this one</param>
    /// <param name="tempestVersion">The Tempest version to check "tempest" requirements against (the launcher passes its own; default: the version this CLI was built with)</param>
    /// <param name="defer">Run every check and stop before writing anything, reporting Deferred (the launcher queues installs this way while the game runs)</param>
    /// <param name="loader">Loader mode: v3 (runtime redirection, default on clean/V3 instances) or v2 (direct replacement)</param>
    /// <param name="priority">For V3 conflicts, keep both mods and place this mod above or below the conflicting mod(s): above or below</param>
    public async Task Install([Argument] string path, [Argument] string modFile, bool replace = false, bool allowUntrusted = false, bool json = false, string? patch = null, bool noDeps = false, bool ignoreTempestVersion = false, string? tempestVersion = null, bool defer = false, string? loader = null, string? priority = null)
    {
        if (!string.IsNullOrWhiteSpace(tempestVersion)) Environment.SetEnvironmentVariable("TEMPEST_VERSION", tempestVersion);
        try
        {
            string? downloaded = null;
            var installedDeps = new List<string>();
            // Entered by the installer once the package is verified; held through the
            // dependencies and the mod itself, so another launcher install cannot interleave.
            using var modLock = new ModLock(path);
            if (!File.Exists(modFile))
            {
                // Not a local file: an http(s) URL, or a repository id ("vexa-crosshair" or "vexa-crosshair@1.3.0").
                RepoPick? pick;
                try
                {
                    (downloaded, pick) = await FetchFromRepoAsync(modFile, patch);
                }
                catch (Exception ex)
                {
                    PrintResult(new ModInstallResult { Success = false, Message = $"Mod file not found: {modFile} ({ex.Message})" }, json);
                    return;
                }
                if (downloaded == null)
                {
                    PrintResult(new ModInstallResult { Success = false, Message = $"Mod file not found: {modFile}" }, json);
                    return;
                }
                modFile = downloaded;
                // What the version declares it needs goes in first, leaves of the tree before
                // the mods that need them, so the mod itself never reports a missing dependency.
                if (pick != null && !noDeps && !defer)
                {
                    var failure = await InstallDependenciesAsync(path, pick, patch, allowUntrusted, ignoreTempestVersion, installedDeps, modLock);
                    if (failure != null)
                    {
                        PrintResult(failure, json);
                        File.Delete(downloaded);
                        return;
                    }
                }
            }

            var installer = ChooseInstallerForInstall(path, modFile, loader);
            var result = await InstallOneAsync(path, modFile, replace, allowUntrusted, ignoreTempestVersion, modLock, defer, installer, priority);
            if (installedDeps.Count > 0) result.InstalledDependencies = installedDeps;

            PrintResult(result, json);
            if (downloaded != null) File.Delete(downloaded);
        }
        catch (Exception ex)
        {
            var fail = new ModInstallResult { Success = false, Message = ex.Message };
            PrintResult(fail, json);
        }
    }

    /// <summary>
    /// Whether a mod installs for V3: as asked, else unless the instance has V2 mods. Without the
    /// modloader DLL a clean instance gets V2, whose mods load whatever starts the game.
    /// </summary>
    internal static bool InstallsAsV3(string? loader, bool hasV2, bool hasV3, bool modLoader)
    {
        if (string.Equals(loader, "v2", StringComparison.OrdinalIgnoreCase)) return false;
        if (string.Equals(loader, "v3", StringComparison.OrdinalIgnoreCase)) return true;
        return !hasV2 && (hasV3 || modLoader);
    }

    private static IModInstaller ChooseInstallerForInstall(string gamePath, string modFile, string? loader)
    {
        var format = ModFormatDetector.Detect(modFile);
        if (format != ModFormatVersion.V2)
            return ModInstallerFactory.Create(format);

        var existing = File.Exists(GetMetadataPath(gamePath)) ? LoadMetadata(gamePath) : [];
        var hasUnmigratedV2 = existing.Any(m => string.Equals(m.Kind, "V2", StringComparison.OrdinalIgnoreCase) && !m.IsV3);
        var hasV3 = existing.Any(m => m.IsV3) || GameInstances.IsShared(gamePath);
        return InstallsAsV3(loader, hasUnmigratedV2, hasV3, Launcher.ModLoader.IsAvailable) ? new ModV3Installer() : new ModV2Installer();
    }

    /// <summary>Installs one package under <paramref name="modLock"/> and records it; the install result is returned as is.</summary>
    internal static async Task<ModInstallResult> InstallOneAsync(string path, string modFile, bool replace, bool allowUntrusted, bool ignoreTempestVersion, ModLock modLock, bool defer = false, IModInstaller? installer = null, string? priority = null)
    {
        installer ??= ChooseInstallerForInstall(path, modFile, loader: null);
        GameInstances.EnsureLeavesGameFilesAlone(path, installer);
        // Legacy packages have no checks to run ahead; deferring them only reports so.
        if (defer && installer is not (ModV2Installer or ModV3Installer))
            return new ModInstallResult { Success = false, Deferred = true, Message = $"'{Path.GetFileName(modFile)}' was not installed (--defer)." };
        // Mods an install replaces give their files back, which the running game must accept again too.
        var filesBefore = ModGameFiles(LoadMetadata(path)).ToList();
        var result = installer switch
        {
            ModV3Installer v3 => await v3.InstallAsync(path, modFile, replace, allowUntrusted, modLock, ignoreTempestVersion, defer, priority),
            ModV2Installer v2 => await v2.InstallAsync(path, modFile, replace, allowUntrusted, modLock, ignoreTempestVersion, defer),
            _ => await installer.InstallAsync(path, modFile, replace, allowUntrusted, modLock),
        };

        if (result.Success && result.Mod != null)
        {
            var beforeRecording = LoadMetadata(path);
            result.DeltaTargetsToResolve.UnionWith(DeltaResolver.AffectedFiles(beforeRecording,
                beforeRecording.Where(m => string.Equals(m.Name, result.Mod.Name, StringComparison.OrdinalIgnoreCase))));
            RecordInstall(path, result.Mod);
            var afterRecording = LoadMetadata(path);
            if (result.Mod.IsV3 || afterRecording.Any(m => m.IsV3))
                await V3Resolver.ResolveAndReportAsync(path, requireSuccess: true, installedMods: afterRecording);
            if (!result.Mod.IsV3)
                await DeltaResolver.ResolveAndReportAsync(path, result.DeltaTargetsToResolve, requireSuccess: true);
            var filesAfter = ModGameFiles(afterRecording);
            var changed = filesBefore.Except(filesAfter, StringComparer.OrdinalIgnoreCase).Concat(ModGameFiles([result.Mod]));
            Launcher.PackageHashes.ApplyToRunning(path, changed);
        }
        return result;
    }

    /// <summary>The game files the mods replace or rebuild from deltas, enabled or not.</summary>
    private static IEnumerable<string> ModGameFiles(IEnumerable<ModRecord> mods) =>
        mods.SelectMany(m => m.OwnedFiles.Concat(m.DeltaFiles));

    /// <summary>Records an installed mod in place of one with its name, keeping that one's install date, load order and place in the list.</summary>
    private static void RecordInstall(string path, ModRecord mod)
    {
        var mods = LoadMetadata(path);
        var replaced = mods.FirstOrDefault(m =>
            string.Equals(m.Id, mod.Id, StringComparison.OrdinalIgnoreCase) ||
            string.Equals(m.Name, mod.Name, StringComparison.OrdinalIgnoreCase));
        if (replaced != null)
        {
            mod.InstalledAt = replaced.InstalledAt;
            mod.LoadOrder ??= replaced.LoadOrder;
        }
        mods.RemoveAll(m =>
            string.Equals(m.Id, mod.Id, StringComparison.OrdinalIgnoreCase) ||
            string.Equals(m.Name, mod.Name, StringComparison.OrdinalIgnoreCase));
        if (mod.LoadOrder.HasValue)
        {
            mods.Add(mod);
            mods = OrderForDisplay(mods);
        }
        else
        {
            var at = mods.FindIndex(m => m.InstalledAt > mod.InstalledAt);
            mods.Insert(at < 0 ? mods.Count : at, mod);
        }
        SaveMetadata(path, mods);
    }

    /// <summary>A version picked on the repository, so its dependencies can be looked up.</summary>
    private sealed record RepoPick(string Id, string Version);

    /// <summary>
    /// Installs what <paramref name="pick"/> declares it needs and does not have yet, as the
    /// repository resolves it. A dependency the repository cannot resolve is only reported on
    /// stderr (the mod's own install result lists it as missing). Returns the failing install
    /// result when a dependency refuses to install, else null.
    /// </summary>
    private static async Task<ModInstallResult?> InstallDependenciesAsync(string path, RepoPick pick, string? patch, bool allowUntrusted, bool ignoreTempestVersion, List<string> installed, ModLock modLock)
    {
        RepoResolution resolution;
        using var repo = new ModRepoClient();
        try
        {
            resolution = await repo.GetDependenciesAsync(pick.Id, pick.Version, patch, ModDependencies.TempestVersion);
        }
        catch (Exception ex)
        {
            await Console.Error.WriteLineAsync($"Warning: could not resolve the dependencies of {pick.Id}: {ex.Message}");
            return null;
        }
        if (resolution.Items.Count == 0) return null;
        await modLock.EnterAsync();
        var mods = LoadMetadata(path);
        // Breadth first from the mod: reversed, a dependency's own dependencies land first.
        foreach (var item in Enumerable.Reverse(resolution.Items))
        {
            var current = mods.FirstOrDefault(m => string.Equals(m.Id, item.Id, StringComparison.OrdinalIgnoreCase));
            if (current is { Enabled: true } && item.Requirements.All(r => SemverRange.Satisfies(current.Version, r))) continue;
            if (item.Resolved == null)
            {
                var why = item.Problem == "not_found" ? "is not on the repository" : "has no published version that fits";
                await Console.Error.WriteLineAsync($"Warning: {pick.Id} needs {item.Id} ({string.Join(", ", item.Requirements.Select(r => r.Length == 0 ? "any version" : r))}), which {why}.");
                continue;
            }
            if (current is { Enabled: false } && SemverRange.Satisfies(current.Version, string.Join(" ", item.Requirements)))
            {
                // Installed at a fitting version, only switched off.
                await CreateInstaller(current).EnableAsync(path, current);
                current.Enabled = true;
                current.Verified = false;
                SaveMetadata(path, mods);
                installed.Add($"{current.Id}@{current.Version}");
                continue;
            }
            var dest = Path.Combine(Path.GetTempPath(), $"tempest-{Guid.NewGuid():N}.tempest");
            try
            {
                await Console.Error.WriteLineAsync($"Installing dependency {item.Id} {item.Resolved.Version} (needed by {string.Join(", ", item.RequiredBy)})");
                await repo.DownloadAsync(item.Id, item.Resolved.Version, dest);
                var result = await InstallOneAsync(path, dest, replace: true, allowUntrusted, ignoreTempestVersion, modLock);
                if (!result.Success)
                {
                    result.Message = $"dependency {item.Id} {item.Resolved.Version}: {result.Message}";
                    return result;
                }
                installed.Add($"{item.Id}@{item.Resolved.Version}");
                mods = LoadMetadata(path);
            }
            finally
            {
                if (File.Exists(dest)) File.Delete(dest);
            }
        }
        return null;
    }

    /// <summary>
    /// Resolves a URL or a repository id (optionally "id@version") to a downloaded package in the
    /// temp folder (with the id and version when it came from the repository), or null when the
    /// spec is neither.
    /// </summary>
    private static async Task<(string? File, RepoPick? Pick)> FetchFromRepoAsync(string spec, string? patch)
    {
        var dest = Path.Combine(Path.GetTempPath(), $"tempest-{Guid.NewGuid():N}.tempest");
        if (spec.StartsWith("http://", StringComparison.OrdinalIgnoreCase) || spec.StartsWith("https://", StringComparison.OrdinalIgnoreCase))
        {
            using var http = new HttpClient { Timeout = TimeSpan.FromMinutes(30) };
            using var res = await http.GetAsync(spec, HttpCompletionOption.ResponseHeadersRead);
            res.EnsureSuccessStatusCode();
            await using var file = File.Create(dest);
            await res.Content.CopyToAsync(file);
            return (dest, null);
        }
        var at = spec.IndexOf('@');
        var id = at < 0 ? spec : spec[..at];
        var wanted = at < 0 ? null : spec[(at + 1)..];
        if (!System.Text.RegularExpressions.Regex.IsMatch(id, "^[a-z0-9][a-z0-9._-]{1,63}$")) return (null, null);

        using var repo = new ModRepoClient();
        var versions = (await repo.GetVersionsAsync(id)).Where(v => v.Status == "approved").ToList();
        if (versions.Count == 0) throw new Exception($"no published version of {id} on {repo.BaseUri.Host}");
        RepoVersion? pick;
        if (wanted != null)
            pick = versions.FirstOrDefault(v => v.Version == wanted) ?? throw new Exception($"{id} has no version {wanted}");
        else
        {
            var tempest = ModDependencies.TempestVersion;
            var candidates = versions
                .Where(v => patch == null || Compatible(v.Compat, patch))
                .Where(v => ModDependencies.UnmetTempestRequirement(v.Dependencies.Select(d => new ModDependency { Id = d.Id, Requirement = d.Requirement }), tempest) == null)
                .ToList();
            if (candidates.Count == 0) throw new Exception(patch == null ? $"no version of {id} runs on Tempest {tempest}" : $"no version of {id} is compatible with patch {patch}" + (tempest == null ? "" : $" and Tempest {tempest}"));
            pick = candidates.OrderByDescending(v => v.Version, SemverComparer.Instance).First();
        }
        await repo.DownloadAsync(id, pick.Version, dest);
        return (dest, new RepoPick(id, pick.Version));
    }

    /// <summary>Mirrors src/lib/compat.ts on the repository: explicit patches or inclusive ranges, numeric by component.</summary>
    internal static bool Compatible(RepoCompat compat, string patch)
    {
        if (compat.Patches.Contains(patch)) return true;
        var n = PatchOrder(patch);
        return compat.Ranges.Any(r => (r.From == null || PatchOrder(r.From) <= n) && (r.To == null || n <= PatchOrder(r.To)));
    }

    private static long PatchOrder(string version)
    {
        var parts = version.Split('.');
        long Part(int i) => parts.Length > i && long.TryParse(parts[i], out var v) ? v : 0;
        return Part(0) * 1_000_000 + Part(1) * 10_000 + Part(2);
    }

    /// <summary>Searches the mod repository</summary>
    /// <param name="query">Words to match in name, summary, id, tags or author</param>
    /// <param name="patch">Only mods compatible with this Paladins patch (e.g. 0.57)</param>
    /// <param name="kind">assets, scripts or native</param>
    /// <param name="json">Output as JSON</param>
    public async Task<int> Search([Argument] string? query = null, string? patch = null, string? kind = null, bool json = false)
    {
        try
        {
            using var repo = new ModRepoClient();
            var page = await repo.SearchAsync(query, patch, kind);
            if (json)
            {
                Console.WriteLine(JsonSerializer.Serialize(page, RepoJsonContext.Default.RepoModPage));
                return 0;
            }
            if (page.Items.Count == 0)
            {
                Console.WriteLine("No mods found.");
                return 0;
            }
            foreach (var mod in page.Items)
            {
                var latest = mod.Latest == null ? "" : $" v{mod.Latest.Version}";
                var trust = mod.Latest?.Signer?.Trust switch { "first-party" => " [Tempest team]", "trusted" => " [trusted]", "unknown" => " [unknown signer]", _ => "" };
                Console.WriteLine($"{mod.Id}{latest}  {mod.Name} by {mod.Owner.DisplayName}  ({mod.Kind}{trust}, {mod.Downloads} installs)");
                Console.WriteLine($"    {mod.Summary}");
                if (mod.Deprecated is { } deprecated)
                    Console.WriteLine($"    Deprecated{(string.IsNullOrEmpty(deprecated.Replacement) ? "" : $", use {deprecated.Replacement} instead")}{(string.IsNullOrEmpty(deprecated.Reason) ? "" : $": {deprecated.Reason}")}");
            }
            if (page.Total > page.Items.Count) Console.WriteLine($"... {page.Total} results, showing {page.Items.Count}. See {repo.BaseUri}mods");
            return 0;
        }
        catch (Exception ex)
        {
            await Console.Error.WriteLineAsync($"Search failed: {ex.Message}");
            return 1;
        }
    }

    /// <summary>Stores an API key for publishing (create one on the website under Settings)</summary>
    /// <param name="apiKey">The tm_live_... key; omit to forget the stored one</param>
    /// <param name="url">Repository URL, for a self-hosted instance</param>
    public async Task<int> Login([Argument] string? apiKey = null, string? url = null)
    {
        var config = RepoConfig.Load();
        if (apiKey == null && url == null)
        {
            config.ApiKey = null;
            config.Save();
            Console.WriteLine("Forgot the stored API key.");
            return 0;
        }
        if (apiKey != null) config.ApiKey = apiKey;
        if (url != null) config.Url = url.TrimEnd('/');
        config.Save();
        try
        {
            using var repo = new ModRepoClient();
            var me = await repo.MeAsync();
            Console.WriteLine($"Signed in to {repo.BaseUri.Host} as {me.DisplayName} (@{me.Handle}, {me.Role}{(me.Team ? ", team" : "")}). Key stored in {RepoConfig.Path}");
            return 0;
        }
        catch (Exception ex)
        {
            await Console.Error.WriteLineAsync($"The key was stored but does not work: {ex.Message}");
            return 1;
        }
    }

    /// <summary>Uploads a signed .tempest package to the mod repository</summary>
    /// <param name="package">The package (from `mod pack` + `mod sign`)</param>
    /// <param name="patch">Compatible patch, repeatable (e.g. --patch 0.56 --patch 0.57)</param>
    /// <param name="from">Start of a compatible patch range (inclusive)</param>
    /// <param name="to">End of a compatible patch range (inclusive); omit for "and later"</param>
    /// <param name="anyPatch">Compatible with every patch (an open range)</param>
    /// <param name="summary">One-line summary; required for a new mod</param>
    /// <param name="tags">Comma-separated tags</param>
    /// <param name="changelog">What changed in this version</param>
    /// <param name="repository">Source repository URL</param>
    /// <param name="aiDisclosure">How generative AI was used to make the mod, shown on its page; an update without it keeps what the mod says</param>
    /// <param name="noAiDisclosure">No generative AI was used: takes back an earlier --ai-disclosure</param>
    /// <param name="json">Output as JSON</param>
    public async Task<int> Publish([Argument] string package, string[]? patch = null, string? from = null, string? to = null, bool anyPatch = false, string? summary = null, string? tags = null, string? changelog = null, string? repository = null, string? aiDisclosure = null, bool noAiDisclosure = false, bool json = false)
    {
        try
        {
            if (!File.Exists(package)) throw new FileNotFoundException("package not found", package);
            aiDisclosure = aiDisclosure?.Trim();
            if (aiDisclosure != null && noAiDisclosure) throw new Exception("use --ai-disclosure <text> or --no-ai-disclosure, not both");
            if (aiDisclosure is { Length: 0 or > MaxAiDisclosure }) throw new Exception($"--ai-disclosure says how generative AI was used, in at most {MaxAiDisclosure} characters");
            var compat = new RepoCompat { Patches = [.. patch ?? []] };
            if (from != null || to != null || anyPatch) compat.Ranges.Add(new RepoCompatRange { From = from, To = to });
            if (compat.Patches.Count == 0 && compat.Ranges.Count == 0) throw new Exception("declare compatibility: --patch <version> (repeatable), --from <version> [--to <version>], or --any-patch");
            var listing = new RepoListing
            {
                Compat = compat,
                Summary = summary,
                Changelog = changelog,
                Repository = repository,
                Tags = tags?.Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries).Select(t => t.ToLowerInvariant()).ToList(),
            };
            var declaresAi = aiDisclosure != null || noAiDisclosure;
            if (declaresAi) listing.DeclareAi(aiDisclosure);
            using var repo = new ModRepoClient();
            var result = await repo.PublishAsync(package, listing, json ? null : s => Console.Error.WriteLine($"  {s}..."));
            if (declaresAi && result is { State: "done", Result: { ModId: { } id } outcome } && await AiDisclosureProblem(repo, id, aiDisclosure) is { } problem)
                outcome.Warnings.Add(problem);
            if (json)
            {
                Console.WriteLine(JsonSerializer.Serialize(result, RepoJsonContext.Default.RepoIntent));
                return result.State == "done" ? 0 : 1;
            }
            if (result.State == "failed")
            {
                Console.Error.WriteLine("Not accepted:");
                foreach (var e in result.Result?.Errors ?? []) Console.Error.WriteLine($"  - {e}");
                return 1;
            }
            Console.WriteLine($"Uploaded {result.Result?.ModId} v{result.Result?.Version}.");
            foreach (var w in result.Result?.Warnings ?? []) Console.WriteLine($"  warning: {w}");
            var versions = await repo.GetVersionsAsync(result.Result?.ModId ?? "");
            var status = versions.FirstOrDefault(v => v.Id == result.VersionId)?.Status;
            Console.WriteLine(status switch
            {
                "approved" => $"Published: {repo.BaseUri}mods/{result.Result?.ModId}",
                "pending_review" => "Queued for moderation; the dashboard shows the outcome.",
                "rejected" => "Rejected by inspection; see the dashboard for the reasons.",
                _ => $"Status: {status ?? "unknown"}",
            });
            return status == "rejected" ? 1 : 0;
        }
        catch (Exception ex)
        {
            await Console.Error.WriteLineAsync($"Publish failed: {ex.Message}");
            return 1;
        }
    }

    private const int MaxAiDisclosure = 1000;

    /// <summary>
    /// Why the mod does not say what was just declared, or null when it does. The repository drops the
    /// author's disclosure without an error once a moderator has set it, and an older one does not know it.
    /// </summary>
    private static async Task<string?> AiDisclosureProblem(ModRepoClient repo, string id, string? declared)
    {
        try
        {
            var mod = await repo.GetModAsync(id);
            if (mod == null || mod.AiDisclosure == declared) return null;
            return mod.AiDisclosureLocked
                ? "the generative AI disclosure was not changed: a moderator set it"
                : "the generative AI disclosure was not saved: add it on the website";
        }
        catch (Exception)
        {
            return null; // The upload itself went through.
        }
    }

    /// <summary>Lists installed mods for the game instance</summary>
    /// <param name="path">Path to the game folder or executable</param>
    /// <param name="json">Output as JSON</param>
    public async Task List([Argument] string path, bool json = false)
    {
        try
        {
            // Installs running alongside rewrite mods.json; wait rather than read it half-written.
            List<ModRecord> mods;
            using (await ModLock.AcquireAsync(path, readOnly: true)) mods = LoadMetadata(path);
            if (json)
            {
                var result = new ModListResult { Mods = mods };
                Console.WriteLine(JsonSerializer.Serialize(result, ModSourceGenerationContext.Default.ModListResult));
            }
            else
            {
                Console.WriteLine("Installed Mods:");
                if (mods.Count == 0)
                {
                    Console.WriteLine("  No mods installed.");
                }
                foreach (var mod in mods)
                {
                    Console.WriteLine($"  - {mod.Name} (Kind: {mod.Kind}, Enabled: {mod.Enabled})");
                }
            }
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"Error: {ex.Message}");
            Environment.ExitCode = 1;
        }
    }

    /// <summary>Reloads DLLs for a V2 mod into a running game process</summary>
    /// <param name="path">Path to the game folder or executable</param>
    /// <param name="modId">ID of the mod whose DLLs to reload</param>
    /// <param name="json">Output as JSON</param>
    public async Task ReloadDll([Argument] string path, [Argument] string modId, bool json = false)
    {
        try
        {
            var resolvedGame = GameFolderResolver.Resolve(path);
            var binaries64 = Path.Combine(resolvedGame, "Binaries", "Win64");
            var exeFiles = Directory.Exists(binaries64)
                ? Directory.GetFiles(binaries64, "*.exe", SearchOption.TopDirectoryOnly)
                : Directory.GetFiles(Path.Combine(resolvedGame, "Binaries"), "*.exe", SearchOption.AllDirectories);
            var gameExe = exeFiles.FirstOrDefault(f =>
            {
                var name = Path.GetFileNameWithoutExtension(f);
                return !name.Contains("AutoReporter", StringComparison.OrdinalIgnoreCase)
                    && !name.Contains("CrashReport", StringComparison.OrdinalIgnoreCase)
                    && !name.Contains("Launcher", StringComparison.OrdinalIgnoreCase);
            }) ?? exeFiles.FirstOrDefault();
            if (gameExe == null)
            {
                var fail = new ModInstallResult { Success = false, Message = "No game executable found in Binaries directory." };
                PrintResult(fail, json);
                return;
            }

            var exeName = Path.GetFileNameWithoutExtension(gameExe);
            var is64Bit = gameExe.Contains("Win64", StringComparison.OrdinalIgnoreCase);

            var processes = Process.GetProcessesByName(exeName)
                .Where(p => !p.HasExited)
                .ToArray();
            if (processes.Length == 0)
            {
                var fail = new ModInstallResult { Success = false, Message = $"No running process found for '{exeName}'." };
                PrintResult(fail, json);
                return;
            }

            var process = processes[0];
            Console.Error.WriteLine($"[reload] Targeting PID {process.Id}");

            var targetMod = LoadMetadata(path).FirstOrDefault(m => string.Equals(m.Id, modId, StringComparison.OrdinalIgnoreCase));
            var modDir = targetMod != null ? TempestPathUtility.GetModDirectory(resolvedGame, targetMod) : TempestPathUtility.GetLocalV2ModDirectory(resolvedGame, modId);
            var dllsDir = Path.Combine(modDir, "dlls");
            if (!Directory.Exists(dllsDir))
            {
                var fail = new ModInstallResult { Success = false, Message = $"No DLL directory found for mod '{modId}'." };
                PrintResult(fail, json);
                return;
            }

            var dlls = Launcher.ModDlls.ForProcess(dllsDir, is64Bit);
            if (dlls.Count == 0)
            {
                var fail = new ModInstallResult { Success = false, Message = $"No DLL files for a {(is64Bit ? "Win64" : "Win32")} game found for mod '{modId}'." };
                PrintResult(fail, json);
                return;
            }

            var results = await Task.WhenAll(dlls.Select(d => process.InjectLibraryAsync(d, is64Bit)));
            var allSucceeded = results.All(r => r);
            var ok = new ModInstallResult
            {
                Success = allSucceeded,
                Message = allSucceeded
                    ? $"Successfully reloaded {dlls.Count} DLL(s) for mod '{modId}'."
                    : $"Failed to reload some DLLs for mod '{modId}'."
            };
            PrintResult(ok, json);
        }
        catch (Exception ex)
        {
            var fail = new ModInstallResult { Success = false, Message = ex.Message };
            PrintResult(fail, json);
        }
    }

    /// <summary>Removes a mod from the game instance</summary>
    /// <param name="path">Path to the game folder or executable</param>
    /// <param name="modName">Name of the mod to remove (e.g. Tempest Mod.tempest)</param>
    /// <param name="json">Output as JSON</param>
    public async Task Remove([Argument] string path, [Argument] string modName, bool json = false)
    {
        try
        {
            using var modLock = await ModLock.AcquireAsync(path);
            var mods = LoadMetadata(path);
            var mod = mods.FirstOrDefault(m => string.Equals(m.Name, modName, StringComparison.OrdinalIgnoreCase));

            if (mod == null)
            {
                var fail = new ModInstallResult { Success = false, Message = $"Mod not found: {modName}" };
                PrintResult(fail, json);
                return;
            }

            var dependants = ModDependencies.Dependants(mod.Id, mods);
            var installer = CreateInstaller(mod);
            // Only the files this mod's deltas touch: a full resolve hashes every patched package.
            var targets = DeltaResolver.AffectedFiles(mods, [mod]);
            await installer.RemoveAsync(path, mod);
            mods.Remove(mod);
            SaveMetadata(path, mods);
            if (mod.IsV3 || mods.Any(m => m.IsV3))
                await V3Resolver.ResolveAndReportAsync(path, installedMods: mods);
            if (!mod.IsV3)
                await DeltaResolver.ResolveAndReportAsync(path, targets, installedMods: mods);
            Launcher.PackageHashes.ApplyToRunning(path, ModGameFiles([.. mods, mod]));

            var note = dependants.Count == 0 ? "" : $" {string.Join(", ", dependants.Select(d => $"'{d.Name}'"))} depend{(dependants.Count == 1 ? "s" : "")} on it.";
            var ok = new ModInstallResult { Success = true, Message = $"Mod '{modName}' removed successfully.{note}" };
            PrintResult(ok, json);
        }
        catch (Exception ex)
        {
            var fail = new ModInstallResult { Success = false, Message = ex.Message };
            PrintResult(fail, json);
        }
    }

    /// <summary>Enables a mod in the game instance, applying its files back to the game directory</summary>
    /// <param name="path">Path to the game folder or executable</param>
    /// <param name="modName">Name of the mod to enable</param>
    /// <param name="json">Output as JSON</param>
    public async Task Enable([Argument] string path, [Argument] string modName, bool json = false)
    {
        try
        {
            using var modLock = await ModLock.AcquireAsync(path);
            var mods = LoadMetadata(path);
            var mod = mods.FirstOrDefault(m => string.Equals(m.Name, modName, StringComparison.OrdinalIgnoreCase));

            if (mod == null)
            {
                var fail = new ModInstallResult { Success = false, Message = $"Mod not found: {modName}" };
                PrintResult(fail, json);
                return;
            }

            if (mod.Enabled)
            {
                var ok = new ModInstallResult { Success = true, Message = $"Mod '{modName}' is already enabled." };
                PrintResult(ok, json);
                return;
            }

            var incompatible = ModIncompatibility.Find(mod.Id, mod.Version, mod.Incompatible, mods);
            if (incompatible.Count > 0)
            {
                PrintResult(new ModInstallResult
                {
                    Success = false,
                    Conflict = true,
                    IsModConflict = true,
                    Message = $"Mod '{mod.Name}' is incompatible with {string.Join(", ", incompatible.Select(m => $"'{m.Name}'"))}. Disable {(incompatible.Count == 1 ? "it" : "them")} first.",
                    ConflictingMods = incompatible.Select(m => new ModConflictInfo { ModId = m.Id, ModName = m.Name, ModVersion = m.Version, Incompatible = true }).ToList(),
                    NewModName = mod.Name,
                }, json);
                return;
            }

            var installer = CreateInstaller(mod);
            var targets = DeltaResolver.AffectedFiles(mods, [mod]);
            if (mod.IsV3)
            {
                await installer.EnableAsync(path, mod);
                mod.Enabled = true;
                var resolvedGame = GameFolderResolver.Resolve(path);
                var trust = mod.Signer.Length > 0 ? await TrustStore.LoadAsync(resolvedGame) : null;
                var problem = await ModIntegrity.VerifyInstalledAsync(resolvedGame, mod, trust, ModIntegrity.GameFileOwners(resolvedGame, mods));
                if (problem != null) throw new IOException($"Cannot enable '{mod.Name}': {problem}. Reinstall the mod.");
                mod.Verified = true;
                SaveMetadata(path, mods);
                await V3Resolver.ResolveAndReportAsync(path, requireSuccess: true, installedMods: mods);
            }
            else
            {
                await ModFileTransaction.RunAsync(ToggleFiles(path, mod, targets), async () =>
                {
                    await installer.EnableAsync(path, mod);
                    mod.Enabled = true;
                    if (string.Equals(mod.Kind, "V2", StringComparison.OrdinalIgnoreCase))
                    {
                        var resolvedGame = GameFolderResolver.Resolve(path);
                        var trust = mod.Signer.Length > 0 ? await TrustStore.LoadAsync(resolvedGame) : null;
                        var problem = await ModIntegrity.VerifyInstalledAsync(resolvedGame, mod, trust, ModIntegrity.GameFileOwners(resolvedGame, mods));
                        if (problem != null) throw new IOException($"Cannot enable '{mod.Name}': {problem}. Reinstall the mod.");
                        mod.Verified = true;
                    }
                    await DeltaResolver.ResolveAndReportAsync(path, targets, requireSuccess: true, installedMods: mods);
                    SaveMetadata(path, mods);
                });
            }
            Launcher.PackageHashes.ApplyToRunning(path, ModGameFiles([mod]));

            var result = new ModInstallResult { Success = true, Message = $"Mod '{modName}' enabled successfully." };
            PrintResult(result, json);
        }
        catch (Exception ex)
        {
            var fail = new ModInstallResult { Success = false, Message = ex.Message };
            PrintResult(fail, json);
        }
    }

    /// <summary>Disables a mod in the game instance, reverting its file changes while keeping the mod data</summary>
    /// <param name="path">Path to the game folder or executable</param>
    /// <param name="modName">Name of the mod to disable</param>
    /// <param name="json">Output as JSON</param>
    public async Task Disable([Argument] string path, [Argument] string modName, bool json = false)
    {
        try
        {
            using var modLock = await ModLock.AcquireAsync(path);
            var mods = LoadMetadata(path);
            var mod = mods.FirstOrDefault(m => string.Equals(m.Name, modName, StringComparison.OrdinalIgnoreCase));

            if (mod == null)
            {
                var fail = new ModInstallResult { Success = false, Message = $"Mod not found: {modName}" };
                PrintResult(fail, json);
                return;
            }

            if (!mod.Enabled)
            {
                var ok = new ModInstallResult { Success = true, Message = $"Mod '{modName}' is already disabled." };
                PrintResult(ok, json);
                return;
            }

            var dependants = ModDependencies.Dependants(mod.Id, mods);
            var installer = CreateInstaller(mod);
            var targets = DeltaResolver.AffectedFiles(mods, [mod]);
            if (mod.IsV3)
            {
                await installer.DisableAsync(path, mod);
                mod.Enabled = false;
                SaveMetadata(path, mods);
                await V3Resolver.ResolveAndReportAsync(path, requireSuccess: true, installedMods: mods);
            }
            else
            {
                await ModFileTransaction.RunAsync(ToggleFiles(path, mod, targets), async () =>
                {
                    await installer.DisableAsync(path, mod);
                    mod.Enabled = false;
                    await DeltaResolver.ResolveAndReportAsync(path, targets, requireSuccess: true, installedMods: mods);
                    SaveMetadata(path, mods);
                });
            }
            Launcher.PackageHashes.ApplyToRunning(path, ModGameFiles([mod]));

            var note = dependants.Count == 0 ? "" : $" {string.Join(", ", dependants.Select(d => $"'{d.Name}'"))} depend{(dependants.Count == 1 ? "s" : "")} on it.";
            var result = new ModInstallResult { Success = true, Message = $"Mod '{modName}' disabled successfully.{note}" };
            PrintResult(result, json);
        }
        catch (Exception ex)
        {
            var fail = new ModInstallResult { Success = false, Message = ex.Message };
            PrintResult(fail, json);
        }
    }

    private static IEnumerable<string> ToggleFiles(string path, ModRecord mod, IReadOnlyCollection<string> targets)
    {
        var resolvedGame = GameFolderResolver.Resolve(path);
        // Restore metadata last, after the files it describes.
        yield return GetMetadataPath(path);
        foreach (var file in mod.OwnedFiles) yield return file;
        if (string.Equals(mod.Kind, "V2", StringComparison.OrdinalIgnoreCase))
        {
            var snapshotDir = Path.Combine(TempestPathUtility.GetLocalV2ModDirectory(resolvedGame, mod.Id), "files");
            if (Directory.Exists(snapshotDir))
            {
                foreach (var file in Directory.EnumerateFiles(snapshotDir, "*.ini", SearchOption.AllDirectories))
                {
                    var relative = Path.GetRelativePath(snapshotDir, file);
                    yield return Path.Combine(resolvedGame, relative);
                    yield return TempestPathUtility.GetLocalV2IniBackupPath(resolvedGame, mod.Id, relative);
                }
            }
        }
        else
        {
            yield return Path.Combine(resolvedGame, "ChaosGame", "Config", "DefaultEngine.ini");
        }
        if (targets.Count == 0) yield break;
        yield return DeltaResolver.StatePath(resolvedGame);
        foreach (var file in targets)
        {
            yield return file;
            yield return file + ".tempest-resolving";
            // A target outside the game folder is refused by the resolver; it has no backup here.
            var relative = Path.GetRelativePath(resolvedGame, file);
            if (!GamePath.IsOutside(relative)) yield return TempestPathUtility.GetLocalV2BackupPath(resolvedGame, relative);
        }
    }

    /// <summary>Disables every enabled mod whose signing key is on the untrusted list (DLLs and Lua alike).</summary>
    internal static async Task DisableRevokedModsAsync(string path)
    {
        try
        {
            if (!File.Exists(GetMetadataPath(path))) return;
            using var modLock = await ModLock.AcquireAsync(path);
            var mods = LoadMetadata(path);
            var revoked = new List<ModRecord>();
            TrustStore? trust = null;
            foreach (var mod in mods.Where(m => m.Enabled && m.Signer.Length > 0))
            {
                trust ??= await TrustStore.LoadAsync(GameFolderResolver.Resolve(path));
                if (trust.IsRevoked(mod.Signer)) revoked.Add(mod);
            }
            if (revoked.Count == 0) return;

            foreach (var mod in revoked)
            {
                await CreateInstaller(mod).DisableAsync(path, mod);
                mod.Enabled = false;
                await Console.Error.WriteLineAsync($"Warning: disabled '{mod.Name}': the key it was signed with ({mod.Signer}) has been revoked.");
            }
            SaveMetadata(path, mods);
            if (revoked.Any(m => !m.IsV3))
                await DeltaResolver.ResolveAndReportAsync(path);
            if (revoked.Any(m => m.IsV3))
                await V3Resolver.ResolveAndReportAsync(path, installedMods: mods);
        }
        catch (Exception ex)
        {
            await Console.Error.WriteLineAsync($"Warning: could not check installed mods for revoked keys: {ex.Message}");
        }
    }

    internal static IModInstaller CreateInstaller(ModRecord mod)
    {
        if (mod.IsV3)
            return new ModV3Installer();
        if (string.Equals(mod.Kind, "V2", StringComparison.OrdinalIgnoreCase))
            return new ModV2Installer();

        try
        {
            return ModInstallerFactory.CreateForFile(mod.Name);
        }
        catch
        {
            return new ModV1Installer();
        }
    }

    /// <summary>Renames a mod in the game instance</summary>
    /// <param name="path">Path to the game folder or executable</param>
    /// <param name="oldName">Old name of the mod</param>
    /// <param name="newName">New name of the mod</param>
    /// <param name="json">Output as JSON</param>
    public async Task Rename([Argument] string path, [Argument] string oldName, [Argument] string newName, bool json = false)
    {
        try
        {
            using var modLock = await ModLock.AcquireAsync(path);
            var mods = LoadMetadata(path);
            var mod = mods.FirstOrDefault(m => string.Equals(m.Name, oldName, StringComparison.OrdinalIgnoreCase));

            if (mod == null)
            {
                var fail = new ModInstallResult { Success = false, Message = $"Mod not found: {oldName}" };
                PrintResult(fail, json);
                return;
            }

            mod.Name = newName;
            SaveMetadata(path, mods);

            var ok = new ModInstallResult { Success = true, Message = $"Mod renamed to '{newName}' successfully.", Mod = mod };
            PrintResult(ok, json);
        }
        catch (Exception ex)
        {
            var fail = new ModInstallResult { Success = false, Message = ex.Message };
            PrintResult(fail, json);
        }
    }

    /// <summary>Installs multiple mods into the game instance</summary>
    /// <param name="path">Path to the game folder or executable</param>
    /// <param name="modFiles">List of mod files to install</param>
    /// <param name="replace">Overwrite existing mods</param>
    /// <param name="allowUntrusted">Install code (DLLs, Lua) signed by a key that is not trusted</param>
    /// <param name="json">Output as JSON</param>
    public async Task InstallBulk([Argument] string path, string[] modFiles, bool replace = false, bool allowUntrusted = false, bool json = false)
    {
        var results = new List<ModInstallResult>();
        using var modLock = new ModLock(path);
        foreach (var file in modFiles)
        {
            try
            {
                if (!File.Exists(file))
                {
                    results.Add(new ModInstallResult { Success = false, Message = $"Mod file not found: {file}" });
                    continue;
                }

                var installer = ModInstallerFactory.CreateForFile(file);
                GameInstances.EnsureLeavesGameFilesAlone(path, installer);
                var result = await installer.InstallAsync(path, file, replace, allowUntrusted, modLock);

                if (result.Success && result.Mod != null) RecordInstall(path, result.Mod);
                results.Add(result);
            }
            catch (Exception ex)
            {
                results.Add(new ModInstallResult { Success = false, Message = $"{Path.GetFileName(file)}: {ex.Message}" });
            }
        }

        if (json)
        {
            var bulkResult = new ModBulkResult { Results = results };
            Console.WriteLine(JsonSerializer.Serialize(bulkResult, ModSourceGenerationContext.Default.ModBulkResult));
        }
        else
        {
            foreach (var res in results)
            {
                Console.WriteLine($"{(res.Success ? "Success" : "Failed")}: {res.Message}");
            }
        }
    }

    private static void PrintResult(ModInstallResult result, bool json)
    {
        if (json)
        {
            Console.WriteLine(JsonSerializer.Serialize(result, ModSourceGenerationContext.Default.ModInstallResult));
        }
        else
        {
            if (result.Success)
            {
                Console.WriteLine($"Success: {result.Message}");
            }
            else if (result.Unverified)
            {
                Console.WriteLine($"Unverified: {result.Message}");
            }
            else if (result.Conflict)
            {
                Console.WriteLine($"Conflict: {result.Message}");
            }
            else
            {
                Console.WriteLine($"Error: {result.Message}");
            }
        }
    }

    /// <summary>Tells what made a mod and whether it is of today's format (deltas, build information); exits 1 when it is outdated</summary>
    /// <param name="package">The mod: a .tempest or .zip package, a mod folder, or a game file of the first mod format</param>
    /// <param name="game">A game folder: only files it has count as replaced whole (without it, files shipped whole are listed but not judged)</param>
    /// <param name="json">Output as JSON</param>
    public async Task<int> Check([Argument] string package, string? game = null, bool json = false)
    {
        try
        {
            ModBuild build;
            if (Directory.Exists(package))
                build = ModBuild.Inspect(await File.ReadAllTextAsync(Path.Combine(package, "manifest.toml")), ModBuild.EntriesOf(package));
            else if (File.Exists(package))
                build = ModBuild.InspectFile(package);
            else
                throw new Exception($"{package} does not exist");
            var (current, reasons) = build.Check(game == null ? null : GameFolderResolver.Resolve(game));
            var result = new ModCheckResult { Success = true, Current = current, Reasons = reasons, Build = build };
            if (json)
                Console.WriteLine(JsonSerializer.Serialize(result, ModSourceGenerationContext.Default.ModCheckResult));
            else
            {
                Console.WriteLine($"Format {build.Format}, made by {build.Tool}{(build.ToolVersion is { } v ? " " + v : "")}{(build.UpgradedFrom is { } u ? $" (upgraded from {u})" : "")}");
                Console.WriteLine($"  {build.Deltas} delta(s), version {build.DeltaVersion}, {build.Compression}; {build.SharedObjects} shared object(s); {build.WholeFiles.Count} game-format file(s) whole");
                foreach (var f in build.WholeFiles.Take(10)) Console.WriteLine($"    whole: {f}");
                Console.WriteLine(current ? "Up to date." : $"Outdated: {string.Join("; ", reasons)}.");
            }
            return current ? 0 : 1;
        }
        catch (Exception ex)
        {
            if (json) Console.WriteLine(JsonSerializer.Serialize(new ModCheckResult { Success = false, Error = ex.Message }, ModSourceGenerationContext.Default.ModCheckResult));
            else await Console.Error.WriteLineAsync($"Failed to check the mod: {ex.Message}");
            return 2;
        }
    }

    /// <summary>Packages a mod directory into a .tempest mod package, optionally signing it</summary>
    /// <param name="sourceDir">Path to the mod folder containing manifest.toml, files/, dlls/ etc</param>
    /// <param name="outputZip">Path to the output .tempest or .zip file</param>
    /// <param name="key">Private key file to sign the mod with (from `mod gen-key`)</param>
    public async Task<int> Pack([Argument] string sourceDir, [Argument] string outputZip, string? key = null)
    {
        try
        {
            var fullSourceDir = Path.GetFullPath(sourceDir);
            if (!File.Exists(Path.Combine(fullSourceDir, "manifest.toml")))
            {
                await Console.Error.WriteLineAsync($"Error: manifest.toml not found in source directory: {sourceDir}");
                return 1;
            }

            var secretKey = key == null ? null : ModSigning.ReadSecretKey(await File.ReadAllTextAsync(key));
            PackDirectory(fullSourceDir, outputZip, secretKey);

            Console.WriteLine(secretKey == null
                ? $"Packed '{outputZip}' (unsigned)"
                : $"Packed '{outputZip}', signed by {ModSigning.Describe(secretKey.PublicKey)}");
            return 0;
        }
        catch (Exception ex)
        {
            await Console.Error.WriteLineAsync($"Failed to pack mod: {ex.Message}");
            return 1;
        }
    }

    /// <summary>
    /// Zips a mod folder into a package and seals it (CHECKSUMS, and a signature when
    /// <paramref name="secretKey"/> is given). The package's manifest gets the <c>[build]</c> table
    /// (<see cref="ModBuild"/>): the tool the folder's manifest names, as <paramref name="adjust"/>
    /// changes it, and what the files are; the folder itself is left as it is.
    /// </summary>
    private static ModBuild PackDirectory(string sourceDir, string outputZip, PgpSecretKey? secretKey, Action<ModBuild>? adjust = null)
    {
        var manifest = File.ReadAllText(Path.Combine(sourceDir, "manifest.toml"));
        var build = ModBuild.Inspect(manifest, ModBuild.EntriesOf(sourceDir));
        build.PackedBy = $"tempest {ModDependencies.TempestVersion ?? "dev"}";
        adjust?.Invoke(build);
        if (File.Exists(outputZip)) File.Delete(outputZip);
        using (var archive = ZipFile.Open(outputZip, ZipArchiveMode.Create))
        {
            foreach (var file in Directory.GetFiles(sourceDir, "*", SearchOption.AllDirectories))
            {
                var relativePath = Path.GetRelativePath(sourceDir, file).Replace('\\', '/');
                if (ModSigning.IsSealEntry(relativePath)) continue;
                if (relativePath == "manifest.toml")
                {
                    using var w = new StreamWriter(archive.CreateEntry(relativePath).Open(), new System.Text.UTF8Encoding(false));
                    w.Write(build.WriteInto(manifest));
                }
                else archive.CreateEntryFromFile(file, relativePath);
            }
        }
        // Sealing reads the entries back, which a Create-mode archive cannot do.
        using (var archive = ZipFile.Open(outputZip, ZipArchiveMode.Update))
        {
            ModSigning.Seal(archive, secretKey);
        }
        return build;
    }

    /// <summary>Rewrites a mod so that every game file it changes ships as a delta of today's format: whole files and older deltas are made again, smaller, and combine with other mods. The result is a new package next to the old one</summary>
    /// <param name="package">The mod: a .tempest or .zip package, a mod folder, or a .upk, .pck or .dat file of the first mod format</param>
    /// <param name="game">The game folder the mod was made for (the deltas are made against its files)</param>
    /// <param name="output">The package to write (default: next to the mod, named &lt;name&gt;-upgraded.tempest)</param>
    /// <param name="key">Private key file to sign the new package with (the original signature does not cover the new contents)</param>
    /// <param name="fast">Compress with zstd instead of LZMA: much faster to make, about 30 % bigger</param>
    /// <param name="json">Print the report as JSON</param>
    public async Task<int> Upgrade([Argument] string package, string game, string? output = null, string? key = null, bool fast = false, bool json = false)
    {
        var work = Path.Combine(Path.GetTempPath(), "tempest-upgrade-" + Guid.NewGuid().ToString("N"));
        try
        {
            if (!File.Exists(package) && !Directory.Exists(package))
                throw new Exception($"{package} does not exist");
            var input = Path.GetFullPath(package);
            var resolvedGame = GameFolderResolver.Resolve(game);
            output ??= Path.Combine(Path.GetDirectoryName(input.TrimEnd(Path.DirectorySeparatorChar)) ?? ".", Path.GetFileNameWithoutExtension(input.TrimEnd(Path.DirectorySeparatorChar)) + "-upgraded.tempest");
            output = Path.GetFullPath(output);
            if (string.Equals(output, input, StringComparison.OrdinalIgnoreCase))
                throw new Exception("the upgraded package would replace the mod itself: choose another --output");
            var secretKey = key == null ? null : ModSigning.ReadSecretKey(await File.ReadAllTextAsync(key));
            Directory.CreateDirectory(work);
            var modDir = Path.Combine(work, "mod");

            var psi = new ProcessStartInfo(DeltaResolver.FindUpk()) { RedirectStandardError = true, RedirectStandardOutput = true, UseShellExecute = false, CreateNoWindow = true };
            foreach (var a in new[] { "mod", "upgrade", input, "--game", resolvedGame, "-o", modDir }) psi.ArgumentList.Add(a);
            if (fast) psi.ArgumentList.Add("--fast");
            using var process = Process.Start(psi) ?? throw new Exception("could not start upk");
            var stdoutTask = process.StandardOutput.ReadToEndAsync();
            var errors = new List<string>();
            while (await process.StandardError.ReadLineAsync() is { } line)
            {
                // Progress lines go on to the caller's stderr, as the delta resolver's do.
                if (line.StartsWith("[upgrade]", StringComparison.Ordinal)) await Console.Error.WriteLineAsync(line);
                else errors.Add(line);
            }
            await process.WaitForExitAsync();
            var stdout = await stdoutTask;
            if (process.ExitCode != 0)
                throw new Exception(errors.LastOrDefault(l => l.Contains("error", StringComparison.OrdinalIgnoreCase))?.Trim() ?? $"upk exited {process.ExitCode}");
            using var report = JsonDocument.Parse(stdout);
            var upgradedFrom = await DescribeBuildAsync(input);
            PackDirectory(modDir, output, secretKey, b =>
            {
                b.UpgradedFrom = upgradedFrom;
                b.Tool = "tempest-upgrade";
                b.ToolVersion = ModDependencies.TempestVersion;
            });

            var beforeSize = File.Exists(input) ? new FileInfo(input).Length : Directory.GetFiles(input, "*", SearchOption.AllDirectories).Sum(f => new FileInfo(f).Length);
            var after = new FileInfo(output).Length;
            if (json)
            {
                var root = report.RootElement;
                var result = new ModUpgradeResult
                {
                    Success = true,
                    Output = output,
                    Before = beforeSize,
                    After = after,
                    Signed = secretKey != null,
                    Files = root.GetProperty("files").Clone(),
                    SharedBytes = root.TryGetProperty("sharedBytes", out var sb) && sb.TryGetInt64(out var n) ? n : 0,
                };
                Console.WriteLine(JsonSerializer.Serialize(result, ModSourceGenerationContext.Default.ModUpgradeResult));
                return 0;
            }
            foreach (var f in report.RootElement.GetProperty("files").EnumerateArray())
            {
                var text = (string name) => f.TryGetProperty(name, out var v) && v.ValueKind == JsonValueKind.String ? v.GetString() ?? "" : "";
                var size = (string name) => f.TryGetProperty(name, out var v) && v.TryGetInt64(out var n) ? n : 0;
                var line = text("result") switch
                {
                    "delta" => $"  {text("file")}: {text("from")} → delta, {Human(size("before"))} → {Human(size("after"))}",
                    "left out" => $"  {text("file")}: left out ({text("why")})",
                    _ => $"  {text("file")}: {text("why")}",
                };
                Console.WriteLine(line);
            }
            Console.WriteLine($"Upgraded '{Path.GetFileName(input)}' → '{output}': {Human(beforeSize)} → {Human(after)}");
            if (secretKey != null)
                Console.WriteLine($"Signed by {ModSigning.Describe(secretKey.PublicKey)}");
            else
                Console.WriteLine("The new package is not signed: sign it with `tempest mod sign` (a package with DLLs or Lua scripts needs a signature to install).");
            return 0;
        }
        catch (Exception ex)
        {
            if (json) Console.WriteLine(JsonSerializer.Serialize(new ModUpgradeResult { Success = false, Error = ex.Message }, ModSourceGenerationContext.Default.ModUpgradeResult));
            else await Console.Error.WriteLineAsync($"Failed to upgrade the mod: {ex.Message}");
            return 1;
        }
        finally
        {
            try { Directory.Delete(work, true); } catch { }
        }
    }

    /// <summary>What made a mod (a package, folder or bare game file), for <c>upgraded_from</c>: its tool and version, or its mod format when older than 3.</summary>
    private static async Task<string> DescribeBuildAsync(string input)
    {
        string? manifest = null;
        if (Directory.Exists(input))
        {
            var file = Path.Combine(input, "manifest.toml");
            manifest = File.Exists(file) ? await File.ReadAllTextAsync(file) : null;
        }
        else
        {
            try
            {
                using var zip = ZipFile.OpenRead(input);
                if (zip.GetEntry("manifest.toml") is { } entry)
                {
                    using var r = new StreamReader(entry.Open());
                    manifest = await r.ReadToEndAsync();
                }
            }
            catch (InvalidDataException)
            {
                // A bare .upk / .pck / .dat: the first mod format.
            }
        }
        if (manifest == null) return "format 1";
        var b = ModBuild.Declared(manifest);
        return b.Format < ModBuild.CurrentFormat ? $"format {b.Format}" : b.Tool + (b.ToolVersion is { } v ? $" {v}" : "");
    }

    private static string Human(long bytes) => bytes switch
    {
        >= 1_000_000 => $"{bytes / 1_000_000.0:0.0} MB",
        >= 1_000 => $"{bytes / 1_000.0:0.0} KB",
        _ => $"{bytes} B",
    };

    /// <summary>Signs an existing .tempest package in place, rewriting its CHECKSUMS and CHECKSUMS.asc</summary>
    /// <param name="package">Path to the .tempest package</param>
    /// <param name="key">Private key file to sign with; defaults to $TEMPEST_SIGNING_KEY, then the one `mod gen-key` writes by default</param>
    public async Task<int> Sign([Argument] string package, string? key = null)
    {
        try
        {
            var secretKey = ModSigning.ReadSecretKey(await File.ReadAllTextAsync(key ?? TempestPathUtility.GetDefaultSigningKeyPath()));
            using (var archive = ZipFile.Open(package, ZipArchiveMode.Update))
            {
                if (archive.GetEntry("manifest.toml") == null)
                    throw new Exception("not a .tempest package (no manifest.toml)");
                ModSigning.Seal(archive, secretKey);
            }
            Console.WriteLine($"Signed '{package}' with {ModSigning.Describe(secretKey.PublicKey)}");
            return 0;
        }
        catch (Exception ex)
        {
            await Console.Error.WriteLineAsync($"Failed to sign mod: {ex.Message}");
            return 1;
        }
    }

    /// <summary>Checks a package's signature against the trusted and revoked keys; exits 0 only when trusted</summary>
    /// <param name="package">Path to the .tempest package</param>
    /// <param name="gamePath">Game folder whose .tempest/keys should be trusted as well</param>
    public async Task<int> Verify([Argument] string package, string? gamePath = null)
    {
        try
        {
            var trust = await TrustStore.LoadAsync(gamePath == null ? null : GameFolderResolver.Resolve(gamePath));
            using var archive = ZipFile.OpenRead(package);
            var checksums = archive.GetEntry(ModSigning.ChecksumsName);
            if (checksums == null)
            {
                Console.WriteLine("unsigned (no CHECKSUMS)");
                return 1;
            }

            var result = ModSigning.Verify(
                await ReadEntryAsync(checksums),
                archive.GetEntry(ModSigning.SignatureName) is { } asc ? await ReadEntryAsync(asc) : null,
                archive.GetEntry(ModSigning.SignerKeyName) is { } key ? await ReadEntryAsync(key) : null,
                trust);
            Console.WriteLine(result.Trust switch
            {
                ModSigning.Trust.Unsigned => "unsigned (no CHECKSUMS.asc)",
                ModSigning.Trust.Invalid => $"invalid: {result.Problem}",
                ModSigning.Trust.Untrusted => $"untrusted: signed by {result.Signer}",
                ModSigning.Trust.Revoked => $"revoked: signed by {result.Signer}",
                _ => $"trusted: signed by {result.Signer}",
            });
            return result.Trust == ModSigning.Trust.Trusted ? 0 : 1;
        }
        catch (Exception ex)
        {
            await Console.Error.WriteLineAsync($"Failed to verify mod: {ex.Message}");
            return 1;
        }
    }

    /// <summary>Shows where the key lists come from, whether they could be loaded, and the resulting trusted and revoked keys</summary>
    /// <param name="gamePath">Game folder whose .tempest/keys should be included</param>
    public async Task<int> KeyLists(string? gamePath = null)
    {
        var trust = await TrustStore.LoadAsync(gamePath == null ? null : GameFolderResolver.Resolve(gamePath));
        Console.WriteLine($"Key lists: {TrustStore.ListSourceDescription} ({(trust.OfflineReason == null ? "loaded" : $"unavailable: {trust.OfflineReason}; built-in keys only")})");
        Console.WriteLine("Trusted:");
        foreach (var key in trust.TrustedKeys.DistinctBy(ModSigning.Fingerprint))
        {
            var revoked = trust.IsRevoked(ModSigning.Fingerprint(key)) ? " (revoked)" : "";
            Console.WriteLine($"  {ModSigning.Describe(key)}{revoked}");
        }
        Console.WriteLine("Revoked:");
        foreach (var entry in trust.RevokedEntries.Distinct(StringComparer.OrdinalIgnoreCase))
            Console.WriteLine($"  {entry}");
        return trust.OfflineReason == null ? 0 : 1;
    }

    /// <summary>Signs trusted.keys and untrusted.keys for publishing, writing their .asc next to them</summary>
    /// <param name="dir">Folder holding the lists (the repo's keys/)</param>
    /// <param name="key">Private key to sign with; must be one of the list signers in TrustStore.cs</param>
    public async Task<int> SignKeyLists([Argument] string dir, string? key = null)
    {
        try
        {
            var secretKey = ModSigning.ReadSecretKey(await File.ReadAllTextAsync(key ?? TempestPathUtility.GetDefaultSigningKeyPath()));
            foreach (var name in new[] { TrustStore.TrustedListName, TrustStore.UntrustedListName })
            {
                TrustStore.SignList(Path.Combine(dir, name), secretKey);
                Console.WriteLine($"Signed {Path.Combine(dir, name)}.asc");
            }
            return 0;
        }
        catch (Exception ex)
        {
            await Console.Error.WriteLineAsync($"Failed to sign key lists: {ex.Message}");
            return 1;
        }
    }

    /// <summary>Signs a text with the mod signing key and prints the armored detached signature (for example the key-verification challenge from mods.lowrezstudio.com)</summary>
    /// <param name="text">The text to sign; `@path` signs the contents of a file instead</param>
    /// <param name="key">Private key file to sign with; defaults to $TEMPEST_SIGNING_KEY, then the one `mod gen-key` writes by default</param>
    public async Task<int> SignText([Argument] string text, string? key = null)
    {
        try
        {
            var secretKey = ModSigning.ReadSecretKey(await File.ReadAllTextAsync(key ?? TempestPathUtility.GetDefaultSigningKeyPath()));
            var content = text.StartsWith('@') ? await File.ReadAllTextAsync(text[1..]) : text;
            Console.Write(ModSigning.SignText(content, secretKey));
            return 0;
        }
        catch (Exception ex)
        {
            await Console.Error.WriteLineAsync($"Failed to sign: {ex.Message}");
            return 1;
        }
    }

    private static async Task<string> ReadEntryAsync(ZipArchiveEntry entry)
    {
        using var reader = new StreamReader(entry.Open());
        return await reader.ReadToEndAsync();
    }

    /// <summary>Prints the user id and fingerprint of a public or private key file</summary>
    /// <param name="keyFile">A .pub or .key file</param>
    public async Task<int> Fingerprint([Argument] string keyFile)
    {
        try
        {
            var armored = await File.ReadAllTextAsync(keyFile);
            var key = armored.Contains("PRIVATE KEY BLOCK") ? ModSigning.ReadSecretKey(armored).PublicKey : ModSigning.ReadPublicKey(armored);
            Console.WriteLine(ModSigning.Describe(key));
            return 0;
        }
        catch (Exception ex)
        {
            await Console.Error.WriteLineAsync($"Failed to read key: {ex.Message}");
            return 1;
        }
    }

    /// <summary>Generates an RSA keypair for signing mods and trusts the public key on this machine</summary>
    /// <param name="outputPath">Prefix path for output files (e.g. 'mykey' will create 'mykey.key' and 'mykey.pub'); defaults to the key `mod sign` uses</param>
    /// <param name="id">User id stored in the key, shown when a mod signed with it is verified</param>
    /// <param name="gamePath">Optional path to the game folder or executable to also trust the public key there</param>
    public int GenKey([Argument] string? outputPath = null, string id = "tempest@lowrez.studio", string? gamePath = null)
    {
        outputPath ??= Path.ChangeExtension(TempestPathUtility.GetDefaultSigningKeyPath(), null);
        PgpPublicKey publicKey;
        var pubKeyPath = $"{outputPath}.pub";
        try
        {
            publicKey = ModSigning.GenerateKeyPair(id, $"{outputPath}.key", pubKeyPath);
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"Failed to generate keypair: {ex.Message}");
            return 1;
        }

        Console.WriteLine($"Generated private key: {outputPath}.key (keep it secret, it has no passphrase)");
        Console.WriteLine($"Generated public key: {pubKeyPath}");
        Console.WriteLine($"Key: {ModSigning.Describe(publicKey)}");

        // ponytail: auto-trust key by copying to global ~/.tempest/keys/, wine app data, and optionally the local game folder
        try
        {
            var globalKeysDir = TempestPathUtility.GetGlobalKeysDirectory();
            Directory.CreateDirectory(globalKeysDir);
            var destGlobalPubKeyPath = Path.Combine(globalKeysDir, Path.GetFileName(pubKeyPath));
            File.Copy(pubKeyPath, destGlobalPubKeyPath, overwrite: true);
            Console.WriteLine($"Automatically trusted key globally: {destGlobalPubKeyPath}");
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"Warning: Could not save key to global trust store: {ex.Message}");
        }

        string? resolvedGame = null;
        try
        {
            resolvedGame = GameFolderResolver.Resolve(gamePath ?? Directory.GetCurrentDirectory());
        }
        catch (Exception ex)
        {
            if (gamePath != null) Console.Error.WriteLine($"Could not resolve specified game path: {ex.Message}");
        }

        if (resolvedGame != null)
        {
            try
            {
                var keysDir = TempestPathUtility.GetLocalKeysDirectory(resolvedGame);
                Directory.CreateDirectory(keysDir);
                var destPubKeyPath = Path.Combine(keysDir, Path.GetFileName(pubKeyPath));
                File.Copy(pubKeyPath, destPubKeyPath, overwrite: true);
                Console.WriteLine($"Automatically trusted key locally: {destPubKeyPath}");
            }
            catch (Exception ex)
            {
                Console.Error.WriteLine($"Warning: Could not save key to local game trust store: {ex.Message}");
            }
        }
        return 0;
    }

    /// <summary>Migrates an instance's mods from V2 (direct replacement) to V3 runtime loading, or back</summary>
    /// <param name="path">Path to the game folder or executable</param>
    /// <param name="json">Output as JSON</param>
    /// <param name="to">Loader to move the mods to: v3, or v2 for a game started without Tempest</param>
    public async Task<int> Migrate([Argument] string path, bool json = false, string to = "v3")
    {
        try
        {
            void Progress(double fraction, string what) =>
                Console.Error.WriteLine(string.Create(System.Globalization.CultureInfo.InvariantCulture, $"[progress] {Math.Floor(fraction * 100)}% {what}"));
            var result = to.ToLowerInvariant() switch
            {
                "v2" => await ModV3Downgrader.DowngradeAsync(path, Progress),
                "v3" when !Launcher.ModLoader.IsAvailable => new ModMigrationResult
                {
                    Message = "Tempest's modloader DLL is missing, so V3 mods would not load. Reinstall Tempest first; the mods stay on V2.",
                },
                "v3" => await ModV3Migrator.MigrateAsync(path, Progress),
                _ => throw new ArgumentException($"Unknown loader '{to}' (expected v2 or v3)."),
            };
            if (json)
                Console.WriteLine(JsonSerializer.Serialize(result, ModSourceGenerationContext.Default.ModMigrationResult));
            else
                Console.WriteLine(result.Message);
            return result.Success ? 0 : 1;
        }
        catch (Exception ex)
        {
            var fail = new ModMigrationResult { Success = false, Message = ex.Message };
            if (json)
                Console.WriteLine(JsonSerializer.Serialize(fail, ModSourceGenerationContext.Default.ModMigrationResult));
            else
                await Console.Error.WriteLineAsync($"Migration failed: {ex.Message}");
            return 1;
        }
    }

    /// <summary>Reports the modloader mode (V2 vs V3), mod counts, and store path for an instance</summary>
    /// <param name="path">Path to the game folder or executable</param>
    /// <param name="json">Output as JSON</param>
    public int V3Status([Argument] string path, bool json = false)
    {
        try
        {
            var status = ModV3Migrator.GetStatus(path);
            if (json)
                Console.WriteLine(JsonSerializer.Serialize(status, ModSourceGenerationContext.Default.ModV3StatusResult));
            else
                Console.WriteLine($"Mode: {status.Mode} (V3: {status.V3Count}, V2: {status.V2Count}, V1: {status.V1Count}, manifest files: {status.ManifestFiles}, store: {status.StoreDirectory})");
            return 0;
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"Error: {ex.Message}");
            return 1;
        }
    }

    /// <summary>Rebuilds .tempest/v3/manifest.json for the enabled V3 mods in an instance</summary>
    /// <param name="path">Path to the game folder or executable</param>
    /// <param name="json">Output as JSON</param>
    public async Task<int> V3Resolve([Argument] string path, bool json = false)
    {
        try
        {
            using var modLock = await ModLock.AcquireAsync(path);
            var report = await V3Resolver.ResolveAndReportAsync(path, requireSuccess: true);
            if (json)
                Console.WriteLine($"{{\"success\":true,\"total\":{report.Total},\"rebuilt\":{report.Rebuilt},\"cached\":{report.Cached},\"passthrough\":{report.Passthrough},\"removed\":{report.Removed}}}");
            else
                Console.WriteLine($"V3 manifest resolved: {report.Total} file(s) ({report.Rebuilt} rebuilt, {report.Cached} cached, {report.Passthrough} passthrough, {report.Removed} removed).");
            return 0;
        }
        catch (Exception ex)
        {
            if (json)
                Console.WriteLine($"{{\"success\":false,\"message\":{JsonSerializer.Serialize(ex.Message, ModSourceGenerationContext.Default.String)}}}");
            else
                await Console.Error.WriteLineAsync($"Error: {ex.Message}");
            return 1;
        }
    }

    /// <summary>Reorders mods in a V3 instance (comma-separated mod IDs from highest to lowest priority)</summary>
    /// <param name="path">Path to the game folder or executable</param>
    /// <param name="order">Comma-separated mod IDs, highest priority first</param>
    /// <param name="json">Output as JSON</param>
    public async Task<int> Reorder([Argument] string path, [Argument] string order, bool json = false)
    {
        try
        {
            using var modLock = await ModLock.AcquireAsync(path);
            var mods = LoadMetadata(path);
            if (!IsV3Instance(mods))
            {
                var notV3 = new ModReorderResult { Success = false, Message = "Reordering is only available when the instance uses V3 mod loading.", Mods = mods };
                if (json) Console.WriteLine(JsonSerializer.Serialize(notV3, ModSourceGenerationContext.Default.ModReorderResult));
                else await Console.Error.WriteLineAsync($"Error: {notV3.Message}");
                return 1;
            }

            var requested = order.Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
            var byId = mods.ToDictionary(m => m.Id, StringComparer.OrdinalIgnoreCase);
            var ordered = new List<ModRecord>(mods.Count);
            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (var id in requested)
            {
                if (byId.TryGetValue(id, out var mod) && seen.Add(mod.Id))
                    ordered.Add(mod);
            }
            foreach (var mod in mods)
            {
                if (seen.Add(mod.Id))
                    ordered.Add(mod);
            }
            for (var i = 0; i < ordered.Count; i++)
                ordered[i].LoadOrder = i;

            SaveMetadata(path, ordered);
            await V3Resolver.ResolveAndReportAsync(path, requireSuccess: true, installedMods: ordered);

            var ok = new ModReorderResult { Success = true, Message = "Mod order updated.", Mods = ordered };
            if (json) Console.WriteLine(JsonSerializer.Serialize(ok, ModSourceGenerationContext.Default.ModReorderResult));
            else Console.WriteLine(ok.Message);
            return 0;
        }
        catch (Exception ex)
        {
            var fail = new ModReorderResult { Success = false, Message = ex.Message };
            if (json) Console.WriteLine(JsonSerializer.Serialize(fail, ModSourceGenerationContext.Default.ModReorderResult));
            else await Console.Error.WriteLineAsync($"Error: {ex.Message}");
            return 1;
        }
    }

    /// <summary>Deletes unreferenced entries from the shared mod store and cache</summary>
    /// <param name="json">Output as JSON</param>
    public async Task<int> StorePrune(bool json = false)
    {
        try
        {
            var result = await ModStore.PruneAsync();
            if (json)
                Console.WriteLine(JsonSerializer.Serialize(result, ModSourceGenerationContext.Default.ModStorePruneResult));
            else
                Console.WriteLine(result.Message);
            return 0;
        }
        catch (Exception ex)
        {
            var fail = new ModStorePruneResult { Success = false, Message = ex.Message };
            if (json)
                Console.WriteLine(JsonSerializer.Serialize(fail, ModSourceGenerationContext.Default.ModStorePruneResult));
            else
                await Console.Error.WriteLineAsync($"Error: {ex.Message}");
            return 1;
        }
    }
}
