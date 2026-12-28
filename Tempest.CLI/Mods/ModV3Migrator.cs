using System.Security.Cryptography;

namespace Tempest.CLI.Mods;

/// <summary>
/// Migrates existing V2 (direct file-replacement) mods in a game instance to the
/// V3 runtime modloader format:
/// 1. Imports every V2 mod folder into the shared store first.
/// 2. Restores pristine game files from V2 backups and delta state.
/// 3. Cleans up migrated <c>.tempest/v2/</c> folders.
/// 4. Updates <c>mods.json</c> with <c>Loader = "V3"</c> and resolves <c>.tempest/v3/manifest.json</c>.
/// </summary>
public static class ModV3Migrator
{
    public static ModV3StatusResult GetStatus(string gamePath)
    {
        var resolvedGame = GameFolderResolver.Resolve(gamePath);
        var mods = File.Exists(ModCommands.GetMetadataPath(gamePath))
            ? ModCommands.LoadMetadata(gamePath)
            : [];
        var v1 = mods.Count(m => string.Equals(m.Kind, "V1", StringComparison.OrdinalIgnoreCase));
        var v2 = mods.Count(m => string.Equals(m.Kind, "V2", StringComparison.OrdinalIgnoreCase) && !m.IsV3);
        var v3 = mods.Count(m => m.IsV3);
        var mode = (v2, v3, v1) switch
        {
            (0, 0, 0) => "empty",
            (0, > 0, 0) => "v3",
            (> 0, 0, _) => "v2",
            _ => "mixed",
        };
        return new ModV3StatusResult
        {
            Mode = mode,
            V1Count = v1,
            V2Count = v2,
            V3Count = v3,
            CanMigrate = v2 > 0,
            ManifestFiles = V3Resolver.ReadManifestTargets(resolvedGame).Count,
            StoreDirectory = TempestPathUtility.GetGlobalModStoreDirectory(),
        };
    }

    public static async Task<ModMigrationResult> MigrateAsync(string gamePath, Action<double, string>? progress = null)
    {
        var result = new ModMigrationResult();
        var resolvedGame = GameFolderResolver.Resolve(gamePath);

        using var modLock = await ModLock.AcquireAsync(gamePath);
        var mods = ModCommands.LoadMetadata(gamePath);
        var toMigrate = mods
            .Where(m => string.Equals(m.Kind, "V2", StringComparison.OrdinalIgnoreCase) && !m.IsV3)
            .ToList();

        if (toMigrate.Count == 0)
        {
            // Still ensure manifest is resolved for any existing V3 mods.
            if (mods.Any(m => m.IsV3))
            {
                var rep = await V3Resolver.ResolveAndReportAsync(gamePath, requireSuccess: true, installedMods: mods);
                result.ManifestFiles = rep.Total;
            }
            result.Success = true;
            result.Message = "No V2 mods to migrate.";
            return result;
        }

        // Phase 1 (0%..40%): Import every V2 mod directory into the shared store BEFORE touching game files.
        var staged = new List<(ModRecord Mod, ModStore.StoredMod Stored, bool WasEnabled)>();
        var total = toMigrate.Count;
        for (var i = 0; i < toMigrate.Count; i++)
        {
            var mod = toMigrate[i];
            var v2Dir = TempestPathUtility.GetLocalV2ModDirectory(resolvedGame, mod.Id);
            if (Directory.Exists(v2Dir))
            {
                progress?.Invoke((double)i / total * 0.4, $"Importing '{mod.Name}' to shared store");
                var stored = await ModStore.EnsureFromDirectoryAsync(v2Dir, mod.Id);
                if (stored.Reused) result.ReusedFromStoreCount++;
                staged.Add((mod, stored, mod.Enabled));
                continue;
            }

            // Already a V3 mod, but a Tempest from before V3 saved its record without the store key.
            progress?.Invoke((double)i / total * 0.4, $"Looking for '{mod.Name}' in the shared store");
            var recovered = await ModStore.FindLostAsync(mod, resolvedGame) ?? await TryImportFromOriginalPackageAsync(mod);
            if (recovered.HasValue)
            {
                if (recovered.Value.Reused) result.ReusedFromStoreCount++;
                staged.Add((mod, recovered.Value, mod.Enabled));
                continue;
            }

            result.Warnings.Add($"Skipped '{mod.Name}': its files are missing from '{v2Dir}'. Install it again.");
        }
        var skipped = string.Concat(result.Warnings.Select(w => " " + w));

        if (staged.Count == 0)
        {
            result.Success = false;
            result.Message = $"No V2 mod directories could be migrated.{skipped}";
            return result;
        }

        var stagedById = staged.ToDictionary(s => s.Mod.Id, StringComparer.OrdinalIgnoreCase);
        var unmigratedMods = mods.Where(m => !stagedById.ContainsKey(m.Id)).ToList();
        var anyV2Left = unmigratedMods.Any(m => string.Equals(m.Kind, "V2", StringComparison.OrdinalIgnoreCase) && !m.IsV3);

        // Phase 2a (40%..50%): Fast V2 -> V3 delta adoption.
        // Already-built V2 delta outputs whose recorded stamps and stack hash match the migrated
        // mods are staged for the shared cache (leaving .tempest/v3/ with metadata only),
        // and the pristine backup is moved straight back into the game folder.
        progress?.Invoke(0.4, "Adopting already-built delta files");
        var adoptStageDir = Path.Combine(
            TempestPathUtility.GetGlobalV3CacheDirectory(),
            $".adopt-{Environment.ProcessId}-{Guid.NewGuid():N}");
        var adopted = new Dictionary<string, V3Resolver.AdoptedTarget>(StringComparer.OrdinalIgnoreCase);
        var adoptedTargets = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var alreadyRestoredOwned = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var restored = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        var enabledMigrating = staged
            .Where(s => s.WasEnabled)
            .OrderByDescending(s => s.Mod.InstalledAt ?? DateTime.MinValue)
            .ToList();

        Dictionary<string, DeltaResolver.ResolvedFile> v2State;
        try { v2State = DeltaResolver.LoadState(resolvedGame); }
        catch { v2State = new Dictionary<string, DeltaResolver.ResolvedFile>(StringComparer.OrdinalIgnoreCase); }

        if (v2State.Count > 0)
        {
            var unmigratedDeltaTargets = unmigratedMods
                .Where(m => m.Enabled)
                .SelectMany(m => m.DeltaFiles)
                .Select(f => RelativeGamePath(resolvedGame, f))
                .ToHashSet(StringComparer.OrdinalIgnoreCase);
            var unmigratedOwnedTargets = unmigratedMods
                .SelectMany(m => m.OwnedFiles)
                .Select(f => RelativeGamePath(resolvedGame, f))
                .ToHashSet(StringComparer.OrdinalIgnoreCase);

            var deltaStacks = new Dictionary<string, List<(ModRecord Mod, ModStore.StoredMod Stored)>>(StringComparer.OrdinalIgnoreCase);
            foreach (var (mod, stored, _) in staged
                .Where(s => s.WasEnabled)
                .OrderBy(s => s.Mod.InstalledAt ?? DateTime.MinValue)
                .ThenBy(s => s.Mod.Id, StringComparer.OrdinalIgnoreCase))
            {
                foreach (var df in mod.DeltaFiles)
                {
                    var rel = RelativeGamePath(resolvedGame, df);
                    if (GamePath.IsOutside(rel) || unmigratedDeltaTargets.Contains(rel)) continue;
                    if (!deltaStacks.TryGetValue(rel, out var list))
                        deltaStacks[rel] = list = [];
                    list.Add((mod, stored));
                }
            }

            var owners = new Dictionary<string, (ModRecord Mod, ModStore.StoredMod Stored)>(StringComparer.OrdinalIgnoreCase);
            foreach (var (mod, stored, _) in staged.Where(s => s.WasEnabled))
            {
                foreach (var of in mod.OwnedFiles)
                    owners[RelativeGamePath(resolvedGame, of)] = (mod, stored);
            }

            var v2StateChanged = false;
            foreach (var (rawRel, stack) in deltaStacks)
            {
                var canonicalRel = rawRel;
                try { canonicalRel = GamePath.Canonical(resolvedGame, rawRel); } catch { }
                if (!v2State.TryGetValue(canonicalRel, out var v2Entry) && !v2State.TryGetValue(rawRel, out v2Entry))
                    continue;

                var gameFile = Path.GetFullPath(Path.Combine(resolvedGame, canonicalRel));
                var backupPath = GamePath.Resolve(Path.Combine(resolvedGame, ".tempest", "v2", "backup"), canonicalRel);
                if (!File.Exists(gameFile) || !File.Exists(backupPath)) continue;

                var outStamp = DeltaResolver.Recorded(gameFile, v2Entry.Stamps);
                if (outStamp == null || !string.Equals(outStamp.Hash, v2Entry.Output, StringComparison.OrdinalIgnoreCase))
                    continue;

                long baseLen;
                string baseHash;
                string baseId;
                owners.TryGetValue(canonicalRel, out var owner);
                if (owner.Mod == null)
                {
                    var backupStamp = DeltaResolver.Recorded(backupPath, v2Entry.Stamps);
                    if (backupStamp == null) continue;
                    baseLen = backupStamp.Length;
                    baseHash = backupStamp.Hash;
                    baseId = $"pristine:{baseHash}";
                }
                else
                {
                    if (owner.Stored.FileHashes == null) continue;
                    var ownerKey = $"files/{canonicalRel}".Replace('\\', '/');
                    if (!owner.Stored.FileHashes.TryGetValue(ownerKey, out var ownerHash))
                        continue;
                    baseLen = ownerHash.Length;
                    baseHash = ownerHash.Sha256;
                    baseId = $"mod:{owner.Mod.Id}@{owner.Mod.Version}:{baseHash}";
                }

                var adoptedDeltas = new List<V3Resolver.AdoptedDelta>(stack.Count);
                var stackHashes = new List<(ModRecord Mod, string DeltaHash)>(stack.Count);
                var allDeltasOk = true;
                foreach (var (mod, stored) in stack)
                {
                    if (stored.FileHashes == null) { allDeltasOk = false; break; }
                    var deltaRel = $"deltas/{canonicalRel}.tdelta".Replace('\\', '/');
                    if (!stored.FileHashes.TryGetValue(deltaRel, out var dh))
                    {
                        allDeltasOk = false;
                        break;
                    }
                    var storeDeltaPath = GamePath.Resolve(stored.StoreDir, deltaRel);
                    if (!File.Exists(storeDeltaPath))
                    {
                        allDeltasOk = false;
                        break;
                    }
                    adoptedDeltas.Add(new V3Resolver.AdoptedDelta(storeDeltaPath, dh.Length, dh.Sha256));
                    stackHashes.Add((mod, dh.Sha256));
                }
                if (!allDeltasOk) continue;

                var computedStackHash = DeltaResolver.StackHashFromHashes(baseId, stackHashes);
                if (!string.Equals(computedStackHash, v2Entry.Stack, StringComparison.OrdinalIgnoreCase))
                    continue;

                var ext = Path.GetExtension(canonicalRel).ToLowerInvariant();
                var resolver = ext switch
                {
                    ".dat" => "tdelta-dat",
                    ".pck" => "tdelta-pck",
                    _ => "tdelta-upk",
                };

                var stagedOut = Path.Combine(adoptStageDir, canonicalRel);
                try
                {
                    MoveOrCopyDelete(gameFile, stagedOut);
                    var keepBackup = unmigratedOwnedTargets.Contains(canonicalRel);
                    if (keepBackup)
                        File.Copy(backupPath, gameFile, overwrite: true);
                    else
                        MoveOrCopyDelete(backupPath, gameFile);
                }
                catch
                {
                    // If move fails, leave normal restore+rebuild to handle it.
                    continue;
                }

                adopted[canonicalRel.ToLowerInvariant()] = new V3Resolver.AdoptedTarget(
                    resolver,
                    baseLen,
                    baseHash,
                    outStamp.Length,
                    outStamp.Hash,
                    adoptedDeltas,
                    SourcePath: stagedOut);
                adoptedTargets.Add(Path.GetFullPath(gameFile));
                restored.Add(gameFile);
                if (owner.Mod != null)
                    alreadyRestoredOwned.Add(Path.GetFullPath(gameFile));
                v2State.Remove(canonicalRel);
                v2State.Remove(rawRel);
                v2StateChanged = true;
            }

            if (v2StateChanged && anyV2Left)
                DeltaResolver.SaveState(resolvedGame, v2State);
        }

        // Phase 2b (50%..60%): Restore remaining pristine game files by disabling enabled V2 mods
        // in reverse install order and restoring any non-adopted delta-managed files.
        progress?.Invoke(0.5, "Restoring original game files");
        var v2Installer = new ModV2Installer();
        foreach (var (mod, _, _) in enabledMigrating)
        {
            await v2Installer.DisableAsync(gamePath, mod, moveBackups: !anyV2Left, skipOwnedFiles: alreadyRestoredOwned);
            foreach (var f in mod.OwnedFiles) restored.Add(f);
            mod.Enabled = false;
        }

        var deltaTargets = DeltaResolver.AffectedFiles(mods, enabledMigrating.Select(s => s.Mod));
        deltaTargets.ExceptWith(adoptedTargets);
        if (deltaTargets.Count > 0)
        {
            var deltaReport = await DeltaResolver.ResolveAsync(gamePath, targets: deltaTargets, installedMods: mods);
            foreach (var f in deltaReport.Restored) restored.Add(f);
            foreach (var w in deltaReport.Warnings) result.Warnings.Add(w);
            foreach (var e in deltaReport.Errors) result.Warnings.Add(e);
        }

        // Phase 3: Batch store references, update records to V3, assign LoadOrder matching the
        // existing V2 precedence (newest V2 install = LoadOrder 0 / highest priority), and restore
        // original enabled state.
        await ModStore.AddReferencesAsync(staged.Select(s => s.Stored.StoreKey), resolvedGame);
        var orderMap = staged
            .OrderByDescending(s => s.Mod.InstalledAt ?? DateTime.MinValue)
            .ThenByDescending(s => s.Mod.Id, StringComparer.OrdinalIgnoreCase)
            .Select((s, idx) => (s.Mod.Id, Order: idx))
            .ToDictionary(x => x.Id, x => x.Order, StringComparer.OrdinalIgnoreCase);
        foreach (var (mod, stored, wasEnabled) in staged)
        {
            mod.Loader = "V3";
            mod.StoreKey = stored.StoreKey;
            mod.StorePath = stored.StoreDir;
            mod.Enabled = wasEnabled;
            mod.LoadOrder = orderMap[mod.Id];
            mod.MetadataVersion = ModRecord.CurrentMetadataVersion;
        }
        ModCommands.SaveMetadata(gamePath, ModCommands.OrderForDisplay(mods));

        // Phase 4: Remove migrated .tempest/v2/ folders and leftover empty backups.
        foreach (var (mod, _, _) in staged)
        {
            TryDeleteDir(TempestPathUtility.GetLocalV2ModDirectory(resolvedGame, mod.Id));
            TryDeleteDir(TempestPathUtility.GetLocalV2IniBackupDirectory(resolvedGame, mod.Id));
            TryDeleteDir(TempestPathUtility.GetLocalV2BackupDirectory(resolvedGame, mod.Id));
        }

        // Clean up the entire .tempest/v2/ tree if no V2 mods remain (all backups were restored above).
        if (!anyV2Left)
        {
            var v2Root = Path.Combine(resolvedGame, ".tempest", "v2");
            TryDeleteDir(v2Root);
        }

        // Phase 5 (60%..100%): Resolve .tempest/v3/manifest.json.
        progress?.Invoke(0.6, "Generating V3 runtime manifest");
        V3Resolver.Report v3Report;
        try
        {
            v3Report = await V3Resolver.ResolveAndReportAsync(
                gamePath,
                requireSuccess: true,
                installedMods: mods,
                adopted: adopted,
                progress: (fraction, what) => progress?.Invoke(0.6 + fraction * 0.4, what));
        }
        finally
        {
            TryDeleteDir(adoptStageDir);
        }
        result.Warnings.AddRange(v3Report.Warnings);

        result.Success = true;
        result.MigratedCount = staged.Count;
        result.RestoredFiles = restored.Count;
        result.ManifestFiles = v3Report.Total;
        result.Message = $"Migrated {staged.Count} mod(s) to V3 ({result.ReusedFromStoreCount} reused from store, {adopted.Count} delta file(s) adopted, {restored.Count} game file(s) restored, {v3Report.Total} manifest entry/entries).{skipped}";
        return result;
    }

    private static async Task<ModStore.StoredMod?> TryImportFromOriginalPackageAsync(ModRecord mod)
    {
        if (string.IsNullOrWhiteSpace(mod.OriginalPath) || string.IsNullOrWhiteSpace(mod.PackageHash))
            return null;
        if (!File.Exists(mod.OriginalPath))
            return null;
        string actualHash;
        await using (var fs = File.OpenRead(mod.OriginalPath))
            actualHash = Convert.ToHexStringLower(await SHA256.HashDataAsync(fs));
        if (!string.Equals(actualHash, mod.PackageHash, StringComparison.OrdinalIgnoreCase))
            return null;
        return await ModStore.EnsureFromFileAsync(mod.OriginalPath, mod.Id);
    }

    private static string RelativeGamePath(string resolvedGame, string file)
    {
        var relative = Path.IsPathRooted(file) ? Path.GetRelativePath(resolvedGame, file) : file;
        return relative.Replace('\\', '/');
    }

    private static void MoveOrCopyDelete(string source, string destination)
    {
        var dir = Path.GetDirectoryName(destination);
        if (dir != null) Directory.CreateDirectory(dir);
        try
        {
            File.Move(source, destination, overwrite: true);
        }
        catch (IOException)
        {
            File.Copy(source, destination, overwrite: true);
            try { File.Delete(source); } catch { }
        }
    }

    private static void TryDeleteDir(string path)
    {
        if (!Directory.Exists(path)) return;
        try { Directory.Delete(path, recursive: true); } catch { }
    }
}
