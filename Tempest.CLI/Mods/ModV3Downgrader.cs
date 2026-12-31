namespace Tempest.CLI.Mods;

/// <summary>
/// Takes an instance from V3 runtime loading back to V2, which writes mods into the game folder: for
/// a game that is started without Tempest (from Steam, say), where nothing injects the modloader.
/// The opposite of <see cref="ModV3Migrator"/>. A failure puts every file back as it was.
/// </summary>
public static class ModV3Downgrader
{
    /// <summary>What a mod changes, by game-relative path, read from its package folder.</summary>
    private sealed record Contents(ModRecord Mod, string Directory, List<string> Files, List<string> Inis, List<string> Deltas)
    {
        public IEnumerable<string> Targets => Files.Concat(Inis).Concat(Deltas);
    }

    public static async Task<ModMigrationResult> DowngradeAsync(string gamePath, Action<double, string>? progress = null)
    {
        if (GameInstances.IsShared(gamePath))
            return new ModMigrationResult { Message = "Several instances use this game folder, and V2 would give the mods of this one to all of them." };
        var resolvedGame = GameFolderResolver.Resolve(gamePath);
        using var modLock = await ModLock.AcquireAsync(gamePath);
        var mods = ModCommands.LoadMetadata(gamePath);
        // Lowest priority first, so where INIs set the same key the same mod still wins.
        var moving = ModCommands.OrderForV3Apply(mods).Concat(mods.Where(m => m.IsV3 && !m.Enabled)).ToList();
        if (moving.Count == 0) return new ModMigrationResult { Success = true, Message = "No V3 mods to move back to V2." };

        progress?.Invoke(0, "Checking mods");
        var problems = new List<string>();
        var contents = new List<Contents>();
        foreach (var mod in moving)
        {
            var directory = TempestPathUtility.GetModDirectory(resolvedGame, mod);
            if (!Directory.Exists(directory)) problems.Add($"The files of '{mod.Name}' are missing; reinstall or remove it.");
            else contents.Add(Read(resolvedGame, mod, directory, problems));
        }
        var staying = mods.Where(m => !m.IsV3).Select(m => FromRecord(resolvedGame, m)).ToList();
        await FindConflictsAsync(resolvedGame, contents, staying, problems);
        if (problems.Count > 0)
            return new ModMigrationResult { Message = $"V2 cannot load these mods. {string.Join(" ", problems)}", Warnings = problems };

        var storeKeys = moving.Select(m => m.StoreKey).Where(key => key.Length > 0).ToList();
        var targets = contents.SelectMany(c => c.Targets).Distinct(StringComparer.OrdinalIgnoreCase).ToList();
        try
        {
            await ModFileTransaction.RunAsync(ChangedFiles(gamePath, resolvedGame, targets), async () =>
            {
                try
                {
                    await ApplyAsync(gamePath, resolvedGame, mods, contents, progress);
                }
                catch
                {
                    foreach (var mod in moving)
                    {
                        DeleteDirectory(TempestPathUtility.GetLocalV2ModDirectory(resolvedGame, mod.Id));
                        DeleteDirectory(TempestPathUtility.GetLocalV2IniBackupDirectory(resolvedGame, mod.Id));
                    }
                    throw;
                }
            });
        }
        catch (Exception ex)
        {
            return new ModMigrationResult { Message = $"Could not move the mods back to V2, nothing was changed: {ex.Message}" };
        }

        // Only once nothing can fail any more: another instance may be the last to need them.
        foreach (var key in storeKeys) await ModStore.RemoveReferenceAndMaybePruneAsync(key, resolvedGame);
        progress?.Invoke(1, "Done");
        return new ModMigrationResult
        {
            Success = true,
            MigratedCount = moving.Count,
            Message = $"Moved {moving.Count} mod(s) back to V2; they now change the game's files directly.",
        };
    }

    private static async Task ApplyAsync(string gamePath, string resolvedGame, List<ModRecord> mods, List<Contents> contents, Action<double, string>? progress)
    {
        var installer = new ModV2Installer();
        for (var i = 0; i < contents.Count; i++)
        {
            var (mod, directory, files, inis, deltas) = contents[i];
            progress?.Invoke(0.4 * i / contents.Count, $"Copying '{mod.Name}'");
            var modDir = TempestPathUtility.GetLocalV2ModDirectory(resolvedGame, mod.Id);
            DeleteDirectory(modDir);
            foreach (var file in Directory.EnumerateFiles(directory, "*", SearchOption.AllDirectories))
            {
                var relative = Path.GetRelativePath(directory, file).Replace('\\', '/');
                if (string.Equals(relative, ModStore.CompleteMarker, StringComparison.OrdinalIgnoreCase)) continue;
                var copy = Path.Combine(modDir, GamePath.CanonicalEntry(resolvedGame, relative));
                Directory.CreateDirectory(Path.GetDirectoryName(copy)!);
                File.Copy(file, copy);
            }
            // V2 installs back the game's file up once, whether the mod is enabled or not.
            foreach (var file in files)
            {
                var original = Path.Combine(resolvedGame, file);
                var backup = TempestPathUtility.GetLocalV2BackupPath(resolvedGame, file);
                if (!File.Exists(original) || File.Exists(backup)) continue;
                Directory.CreateDirectory(Path.GetDirectoryName(backup)!);
                File.Copy(original, backup);
            }

            string InGame(string relative) => Path.GetFullPath(Path.Combine(resolvedGame, relative));
            mod.Loader = mod.StoreKey = mod.StorePath = "";
            mod.LoadOrder = null;
            mod.MetadataVersion = 2;
            mod.OwnedFiles = files.Select(InGame).ToList();
            mod.InstalledFiles = files.Concat(inis).Select(InGame).ToList();
            mod.DeltaFiles = deltas.Select(InGame).Order(StringComparer.OrdinalIgnoreCase).ToList();
            if (mod.Enabled) await installer.EnableAsync(gamePath, mod);
        }

        await DeltaResolver.ResolveAndReportAsync(gamePath, DeltaResolver.AffectedFiles(mods, contents.Select(c => c.Mod)), requireSuccess: true, installedMods: mods);
        progress?.Invoke(0.9, "Turning V3 off");
        ModCommands.SaveMetadata(gamePath, ModCommands.OrderForDisplay(mods));
        await V3Resolver.ResolveAndReportAsync(gamePath, requireSuccess: true, installedMods: mods, progress: (_, _) => { });
    }

    private static Contents Read(string resolvedGame, ModRecord mod, string directory, List<string> problems)
    {
        var contents = new Contents(mod, directory, [], [], []);
        foreach (var file in Directory.EnumerateFiles(directory, "*", SearchOption.AllDirectories).Order(StringComparer.OrdinalIgnoreCase))
        {
            if (V3Resolver.ClassifyEntry(Path.GetRelativePath(directory, file)) is not var (kind, target)) continue;
            target = GamePath.Canonical(resolvedGame, target).Replace('\\', '/');
            if (GamePath.IsOutside(target)) throw new Exception($"'{mod.Name}' changes '{target}', which is outside the game folder.");
            switch (kind)
            {
                case "json-patch": problems.Add($"'{mod.Name}' patches {target}, which only V3 can do."); break;
                case "delta": contents.Deltas.Add(target); break;
                case "ini": contents.Inis.Add(target); break;
                default: contents.Files.Add(target); break;
            }
        }
        return contents;
    }

    private static Contents FromRecord(string resolvedGame, ModRecord mod)
    {
        List<string> Relative(IEnumerable<string> files) => files.Select(f => Path.GetRelativePath(resolvedGame, f).Replace('\\', '/')).ToList();
        var files = Relative(mod.OwnedFiles).Where(f => !f.EndsWith(".ini", StringComparison.OrdinalIgnoreCase)).ToList();
        return new Contents(mod, TempestPathUtility.GetModDirectory(resolvedGame, mod), files, [], Relative(mod.DeltaFiles));
    }

    /// <summary>What a V2 install would refuse: V3 keeps such mods side by side and lets the priority decide.</summary>
    private static async Task FindConflictsAsync(string resolvedGame, List<Contents> moving, List<Contents> staying, List<string> problems)
    {
        for (var i = 0; i < moving.Count; i++)
        {
            foreach (var other in moving.Skip(i + 1).Concat(staying))
            {
                var mod = moving[i];
                var shared = mod.Files.Intersect(other.Files, StringComparer.OrdinalIgnoreCase).ToList();
                foreach (var target in mod.Deltas.Intersect(other.Deltas, StringComparer.OrdinalIgnoreCase))
                    if (await DeltasConflictAsync(resolvedGame, target, mod, other)) shared.Add(target);
                if (shared.Count > 0)
                    problems.Add($"'{mod.Mod.Name}' and '{other.Mod.Name}' both change {string.Join(", ", shared.Take(3))}{(shared.Count > 3 ? $" and {shared.Count - 3} more" : "")}; remove one of them first.");
            }
        }
    }

    private static async Task<bool> DeltasConflictAsync(string resolvedGame, string target, Contents a, Contents b)
    {
        var deltaA = GamePath.Resolve(a.Directory, $"deltas/{target}.tdelta");
        var deltaB = GamePath.Resolve(b.Directory, $"deltas/{target}.tdelta");
        List<string> shared;
        await using (var streamA = File.OpenRead(deltaA))
        await using (var streamB = File.OpenRead(deltaB))
            shared = DeltaResolver.Keys(streamA).Intersect(DeltaResolver.Keys(streamB), StringComparer.OrdinalIgnoreCase).ToList();
        if (shared.Count == 0 || !target.EndsWith(".upk", StringComparison.OrdinalIgnoreCase)) return shared.Count > 0;
        // Changes to one object may still combine (a movie merged, different properties).
        var real = await DeltaResolver.ConflictsAsync(resolvedGame, target, deltaA, deltaB);
        return real == null || shared.Any(real.Contains);
    }

    /// <summary>Every existing or new file the change may write, for the transaction to put back.</summary>
    private static IEnumerable<string> ChangedFiles(string gamePath, string resolvedGame, List<string> targets)
    {
        yield return ModCommands.GetMetadataPath(gamePath);
        yield return DeltaResolver.StatePath(resolvedGame);
        var v3 = TempestPathUtility.GetLocalV3Directory(resolvedGame);
        if (Directory.Exists(v3))
            foreach (var file in Directory.EnumerateFiles(v3)) yield return file;
        foreach (var target in targets)
        {
            yield return Path.Combine(resolvedGame, target);
            yield return TempestPathUtility.GetLocalV2BackupPath(resolvedGame, target);
        }
    }

    private static void DeleteDirectory(string path)
    {
        if (Directory.Exists(path)) Directory.Delete(path, recursive: true);
    }
}
