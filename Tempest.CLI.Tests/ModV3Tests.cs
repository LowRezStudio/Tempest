using System.IO.Compression;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using Tempest.CLI;
using Tempest.CLI.Launcher;
using Tempest.CLI.Mods;
using Xunit;

namespace Tempest.CLI.Tests;

public class ModV3Tests : IDisposable
{
    private readonly string _root;
    private readonly string _storeDir;
    private readonly string? _prevStore;
    private readonly string? _prevUpk;

    public ModV3Tests()
    {
        _root = Path.Combine(Path.GetTempPath(), $"tempest-v3-tests-{Guid.NewGuid():N}");
        _storeDir = Path.Combine(_root, "appdata-store");
        Directory.CreateDirectory(_storeDir);

        _prevStore = Environment.GetEnvironmentVariable("TEMPEST_MOD_STORE");
        _prevUpk = Environment.GetEnvironmentVariable("TEMPEST_UPK");
        Environment.SetEnvironmentVariable("TEMPEST_MOD_STORE", _storeDir);

        // Locate repo's release/debug upk binary so tests work regardless of CWD.
        var dir = new DirectoryInfo(AppContext.BaseDirectory);
        while (dir != null)
        {
            var candidate = Path.Combine(dir.FullName, "Tempest.UnrealScript", "target", "release", OperatingSystem.IsWindows() ? "upk.exe" : "upk");
            if (File.Exists(candidate))
            {
                Environment.SetEnvironmentVariable("TEMPEST_UPK", candidate);
                break;
            }
            dir = dir.Parent;
        }
    }

    public void Dispose()
    {
        Environment.SetEnvironmentVariable("TEMPEST_MOD_STORE", _prevStore);
        Environment.SetEnvironmentVariable("TEMPEST_UPK", _prevUpk);
        try { Directory.Delete(_root, recursive: true); } catch { }
    }

    private string CreateGameDir(string name)
    {
        var game = Path.Combine(_root, name);
        Directory.CreateDirectory(Path.Combine(game, "Binaries", "Win64"));
        Directory.CreateDirectory(Path.Combine(game, "Engine"));
        Directory.CreateDirectory(Path.Combine(game, "ChaosGame", "Config"));
        Directory.CreateDirectory(Path.Combine(game, "ChaosGame", "CookedPCConsole"));
        Directory.CreateDirectory(Path.Combine(game, "ChaosGame", "Localization", "INT"));
        File.WriteAllText(Path.Combine(game, "ChaosGame", "Config", "DefaultEngine.ini"),
            "[Engine.Engine]\r\nMaxFPS=60\r\n+NativePackages=Core\r\n");
        File.WriteAllBytes(Path.Combine(game, "ChaosGame", "CookedPCConsole", "Sample.upk"),
            Encoding.UTF8.GetBytes("PRISTINE-SAMPLE-UPK"));
        // UTF-16LE with BOM localization file
        File.WriteAllText(Path.Combine(game, "ChaosGame", "Localization", "INT", "ChaosGame.int"),
            "[Champion]\r\nTitle=Original Title\r\nKeep=Yes\r\n", Encoding.Unicode);
        File.WriteAllText(Path.Combine(game, "ChaosGame", "Config", "settings.json"),
            """{"a":1,"nested":{"keep":true,"drop":"old"}}""");
        return game;
    }

    private string CreateModPackage(string fileName, string id, string name, string version, Dictionary<string, byte[]> extraFiles, bool withChecksums = true)
    {
        var pkgPath = Path.Combine(_root, fileName);
        using var fs = File.Create(pkgPath);
        using var zip = new ZipArchive(fs, ZipArchiveMode.Create);

        var entries = new Dictionary<string, byte[]>(extraFiles, StringComparer.OrdinalIgnoreCase)
        {
            ["manifest.toml"] = Encoding.UTF8.GetBytes($"[mod]\nid = \"{id}\"\nname = \"{name}\"\nversion = \"{version}\"\nauthors = [\"Tester\"]\n")
        };

        foreach (var (rel, bytes) in entries)
        {
            var e = zip.CreateEntry(rel);
            using var s = e.Open();
            s.Write(bytes);
        }

        if (withChecksums)
        {
            var sb = new StringBuilder();
            foreach (var (rel, bytes) in entries.OrderBy(kv => kv.Key, StringComparer.OrdinalIgnoreCase))
                sb.AppendLine($"{Convert.ToHexStringLower(SHA256.HashData(bytes))} {rel}");
            var ce = zip.CreateEntry(ModSigning.ChecksumsName);
            using var cs = ce.Open();
            cs.Write(Encoding.UTF8.GetBytes(sb.ToString()));
        }

        return pkgPath;
    }

    [Fact]
    public async Task V3Install_SharedStore_ZeroGameFileModification_AndRefCountedRemoval()
    {
        var game1 = CreateGameDir("game1");
        var game2 = CreateGameDir("game2");

        var pkg = CreateModPackage("combo.tempest", "combo-mod", "Combo Mod", "1.0.0", new()
        {
            ["files/ChaosGame/Config/DefaultEngine.ini"] = Encoding.UTF8.GetBytes("[Engine.Engine]\nMaxFPS=144\n+NativePackages=ModPkg\n"),
            ["files/ChaosGame/Localization/INT/ChaosGame.int"] = Encoding.UTF8.GetBytes("[Champion]\nTitle=Modded Title\n"),
            ["deltas/ChaosGame/Config/settings.json"] = Encoding.UTF8.GetBytes("""{"b":2,"nested":{"drop":null}}"""),
            ["files/ChaosGame/CookedPCConsole/Sample.upk"] = Encoding.UTF8.GetBytes("MODDED-SAMPLE-UPK"),
            ["files/ChaosGame/CookedPCConsole/BrandNew.upk"] = Encoding.UTF8.GetBytes("NEW-VIRTUAL-FILE"),
        });

        using (var l1 = new ModLock(game1))
        {
            var r1 = await ModCommands.InstallOneAsync(game1, pkg, replace: false, allowUntrusted: false, ignoreTempestVersion: false, l1, installer: new ModV3Installer());
            Assert.True(r1.Success, r1.Message);
            Assert.True(r1.Mod!.IsV3);
            Assert.True(Directory.Exists(r1.Mod.StorePath));
            Assert.Contains("installed successfully", r1.Message, StringComparison.OrdinalIgnoreCase);

            // Second instance reuses the exact same AppData store entry.
            using var l2 = new ModLock(game2);
            var r2 = await ModCommands.InstallOneAsync(game2, pkg, replace: false, allowUntrusted: false, ignoreTempestVersion: false, l2, installer: new ModV3Installer());
            Assert.True(r2.Success, r2.Message);
            Assert.Equal(r1.Mod.StoreKey, r2.Mod!.StoreKey);
            Assert.Contains("reused", r2.Message, StringComparison.OrdinalIgnoreCase);

            // Pristine game files are COMPLETELY UNTOUCHED in both instances, and .tempest/v3/ holds only metadata.
            Assert.Equal("PRISTINE-SAMPLE-UPK", File.ReadAllText(Path.Combine(game1, "ChaosGame", "CookedPCConsole", "Sample.upk")));
            Assert.Contains("MaxFPS=60", File.ReadAllText(Path.Combine(game1, "ChaosGame", "Config", "DefaultEngine.ini")));
            Assert.False(File.Exists(Path.Combine(game1, "ChaosGame", "CookedPCConsole", "BrandNew.upk")));
            Assert.False(Directory.Exists(Path.Combine(game1, ".tempest", "v2")));
            Assert.False(Directory.Exists(Path.Combine(game1, ".tempest", "v3", "resolved")));
            Assert.False(Directory.Exists(Path.Combine(game2, ".tempest", "v3", "resolved")));

            // Both instances share the exact same cached resolved outputs!
            var targets = V3Resolver.ReadManifestTargets(game1);
            var targets2 = V3Resolver.ReadManifestTargets(game2);
            Assert.Equal(5, targets.Count);
            Assert.Equal(targets["ChaosGame/Config/DefaultEngine.ini"], targets2["ChaosGame/Config/DefaultEngine.ini"]);
            var cachedIniPath = targets["ChaosGame/Config/DefaultEngine.ini"];
            Assert.True(cachedIniPath.StartsWith(TempestPathUtility.GetGlobalV3CacheDirectory(), StringComparison.OrdinalIgnoreCase));

            var resolvedIni = File.ReadAllText(targets["ChaosGame/Config/DefaultEngine.ini"]);
            Assert.Contains("MaxFPS=144", resolvedIni);
            Assert.Contains("+NativePackages=ModPkg", resolvedIni);
            Assert.Contains("+NativePackages=Core", resolvedIni);

            var resolvedIntBytes = File.ReadAllBytes(targets["ChaosGame/Localization/INT/ChaosGame.int"]);
            Assert.True(resolvedIntBytes.Length >= 2 && resolvedIntBytes[0] == 0xFF && resolvedIntBytes[1] == 0xFE, "UTF-16LE BOM preserved");
            var resolvedInt = Encoding.Unicode.GetString(resolvedIntBytes, 2, resolvedIntBytes.Length - 2);
            Assert.Contains("Title=Modded Title", resolvedInt);
            Assert.Contains("Keep=Yes", resolvedInt);

            var resolvedJson = JsonDocument.Parse(File.ReadAllText(targets["ChaosGame/Config/settings.json"]));
            Assert.Equal(1, resolvedJson.RootElement.GetProperty("a").GetInt32());
            Assert.Equal(2, resolvedJson.RootElement.GetProperty("b").GetInt32());
            Assert.False(resolvedJson.RootElement.GetProperty("nested").TryGetProperty("drop", out _));

            // Remove from game1 -> store & cache copies MUST remain because game2 still references them.
            var storePath = r1.Mod.StorePath;
            await new ModV3Installer().RemoveAsync(game1, r1.Mod);
            Assert.True(Directory.Exists(storePath));
            Assert.True(File.Exists(cachedIniPath));

            // Remove from game2 -> last reference gone -> store copy pruned!
            await new ModV3Installer().RemoveAsync(game2, r2.Mod);
            Assert.False(Directory.Exists(storePath));
        }
    }

    [Fact]
    public async Task V3Reinstall_SamePackage_KeepsStoreEntry()
    {
        var game = CreateGameDir("reinstall");
        Dictionary<string, byte[]> Ini(int fps) => new()
        {
            ["files/ChaosGame/Config/DefaultEngine.ini"] = Encoding.UTF8.GetBytes($"[Engine.Engine]\nMaxFPS={fps}\n"),
        };
        var pkg = CreateModPackage("again.tempest", "again-mod", "Again Mod", "1.0.0", Ini(144));
        var update = CreateModPackage("again2.tempest", "again-mod", "Again Mod", "1.1.0", Ini(240));

        using var lk = new ModLock(game);
        var first = await ModCommands.InstallOneAsync(game, pkg, false, false, false, lk, installer: new ModV3Installer());
        Assert.True(first.Success, first.Message);

        var again = await ModCommands.InstallOneAsync(game, pkg, replace: true, false, false, lk, installer: new ModV3Installer());
        Assert.True(again.Success, again.Message);
        Assert.True(Directory.Exists(again.Mod!.StorePath));

        // A record whose store entry is gone gets it back from a reinstall.
        Directory.Delete(again.Mod.StorePath, recursive: true);
        var repaired = await ModCommands.InstallOneAsync(game, pkg, replace: true, false, false, lk, installer: new ModV3Installer());
        Assert.True(repaired.Success, repaired.Message);
        Assert.True(Directory.Exists(repaired.Mod!.StorePath));

        var updated = await ModCommands.InstallOneAsync(game, update, replace: true, false, false, lk, installer: new ModV3Installer());
        Assert.True(updated.Success, updated.Message);
        Assert.True(Directory.Exists(updated.Mod!.StorePath));
        Assert.False(Directory.Exists(repaired.Mod.StorePath));
    }

    [Fact]
    public async Task V3Conflicts_MergeableFormatsCompose_WholeFilesConflict()
    {
        var game = CreateGameDir("conflicts");

        var ini1 = CreateModPackage("ini1.tempest", "ini-one", "INI One", "1.0.0", new()
        {
            ["files/ChaosGame/Config/DefaultEngine.ini"] = Encoding.UTF8.GetBytes("[Engine.Engine]\n+NativePackages=ModOne\n"),
        });
        var ini2 = CreateModPackage("ini2.tempest", "ini-two", "INI Two", "1.0.0", new()
        {
            ["files/ChaosGame/Config/DefaultEngine.ini"] = Encoding.UTF8.GetBytes("[Engine.Engine]\n+NativePackages=ModTwo\n"),
        });
        var upk1 = CreateModPackage("upk1.tempest", "upk-one", "UPK One", "1.0.0", new()
        {
            ["files/ChaosGame/CookedPCConsole/Sample.upk"] = Encoding.UTF8.GetBytes("UPK-1"),
        });
        var upk2 = CreateModPackage("upk2.tempest", "upk-two", "UPK Two", "1.0.0", new()
        {
            ["files/ChaosGame/CookedPCConsole/Sample.upk"] = Encoding.UTF8.GetBytes("UPK-2"),
        });

        using var lk = new ModLock(game);
        Assert.True((await ModCommands.InstallOneAsync(game, ini1, false, false, false, lk, installer: new ModV3Installer())).Success);
        Assert.True((await ModCommands.InstallOneAsync(game, ini2, false, false, false, lk, installer: new ModV3Installer())).Success);

        var mergedIni = File.ReadAllText(V3Resolver.ReadManifestTargets(game)["ChaosGame/Config/DefaultEngine.ini"]);
        Assert.Contains("+NativePackages=ModOne", mergedIni);
        Assert.Contains("+NativePackages=ModTwo", mergedIni);

        Assert.True((await ModCommands.InstallOneAsync(game, upk1, false, false, false, lk, installer: new ModV3Installer())).Success);
        var conflict = await ModCommands.InstallOneAsync(game, upk2, false, false, false, lk, installer: new ModV3Installer());
        Assert.False(conflict.Success);
        Assert.True(conflict.Conflict);

        // Replace succeeds.
        var replaced = await ModCommands.InstallOneAsync(game, upk2, replace: true, false, false, lk, installer: new ModV3Installer());
        Assert.True(replaced.Success);
    }

    [Fact]
    public async Task V3DisableEnable_UpdatesManifest_AndPrunesResolved()
    {
        var game = CreateGameDir("toggle");
        var pkg = CreateModPackage("tog.tempest", "toggle-mod", "Toggle Mod", "1.0.0", new()
        {
            ["files/ChaosGame/Config/DefaultEngine.ini"] = Encoding.UTF8.GetBytes("[Engine.Engine]\nMaxFPS=240\n"),
        });

        using (var lk = new ModLock(game))
        {
            var r = await ModCommands.InstallOneAsync(game, pkg, false, false, false, lk, installer: new ModV3Installer());
            Assert.True(r.Success);
        }

        var resolvedIniPath = V3Resolver.ReadManifestTargets(game)["ChaosGame/Config/DefaultEngine.ini"];
        Assert.True(File.Exists(resolvedIniPath));

        var cmds = new ModCommands();
        await cmds.Disable(game, "Toggle Mod", json: true);
        Assert.Empty(V3Resolver.ReadManifestTargets(game));
        Assert.False(File.Exists(resolvedIniPath));
        Assert.False(Directory.Exists(Path.Combine(game, ".tempest", "v3", "resolved")));

        await cmds.Enable(game, "Toggle Mod", json: true);
        Assert.Single(V3Resolver.ReadManifestTargets(game));
        Assert.True(File.Exists(resolvedIniPath));
    }

    [Fact]
    public async Task V3Integrity_DetectsTamperingInSharedStore()
    {
        var game = CreateGameDir("integrity");
        var pkg = CreateModPackage("tamper.tempest", "tamper-mod", "Tamper Mod", "1.0.0", new()
        {
            ["files/ChaosGame/CookedPCConsole/Sample.upk"] = Encoding.UTF8.GetBytes("GOOD-CONTENT"),
        });

        ModRecord installed;
        using (var lk = new ModLock(game))
        {
            var r = await ModCommands.InstallOneAsync(game, pkg, false, false, false, lk, installer: new ModV3Installer());
            Assert.True(r.Success);
            installed = r.Mod!;
        }

        // Tamper with the file inside the shared AppData store.
        var tamperedFile = Path.Combine(installed.StorePath, "files", "ChaosGame", "CookedPCConsole", "Sample.upk");
        File.WriteAllText(tamperedFile, "EVIL-CONTENT");

        await ModIntegrity.VerifyAtLaunchAsync(game);
        var modsAfter = ModCommands.LoadMetadata(game);
        Assert.False(modsAfter.Single(m => m.Id == "tamper-mod").Enabled);
    }

    [Fact]
    public async Task MigrateV2ToV3_RestoresPristineFiles_DeduplicatesStore_AndBuildsManifest()
    {
        var game1 = CreateGameDir("mig1");
        var game2 = CreateGameDir("mig2");

        var pkg = CreateModPackage("legacy.tempest", "legacy-mod", "Legacy Mod", "1.0.0", new()
        {
            ["files/ChaosGame/CookedPCConsole/Sample.upk"] = Encoding.UTF8.GetBytes("V2-MODDED-UPK"),
            ["files/ChaosGame/CookedPCConsole/AddedOnly.upk"] = Encoding.UTF8.GetBytes("V2-ADDED-FILE"),
            ["files/ChaosGame/Config/DefaultEngine.ini"] = Encoding.UTF8.GetBytes("[Engine.Engine]\nMaxFPS=120\n"),
        });

        // Install as V2 into both instances (directly modifies game files).
        using (var l1 = new ModLock(game1))
            Assert.True((await ModCommands.InstallOneAsync(game1, pkg, false, false, false, l1, installer: new ModV2Installer())).Success);
        using (var l2 = new ModLock(game2))
            Assert.True((await ModCommands.InstallOneAsync(game2, pkg, false, false, false, l2, installer: new ModV2Installer())).Success);

        Assert.Equal("V2-MODDED-UPK", File.ReadAllText(Path.Combine(game1, "ChaosGame", "CookedPCConsole", "Sample.upk")));
        Assert.True(File.Exists(Path.Combine(game1, "ChaosGame", "CookedPCConsole", "AddedOnly.upk")));
        Assert.Equal("v2", ModV3Migrator.GetStatus(game1).Mode);

        // Migrate instance 1.
        var mig1 = await ModV3Migrator.MigrateAsync(game1);
        Assert.True(mig1.Success, mig1.Message);
        Assert.Equal(1, mig1.MigratedCount);
        Assert.Equal(0, mig1.ReusedFromStoreCount);
        Assert.Equal("v3", ModV3Migrator.GetStatus(game1).Mode);

        // Game 1 files restored to pristine & added file removed.
        Assert.Equal("PRISTINE-SAMPLE-UPK", File.ReadAllText(Path.Combine(game1, "ChaosGame", "CookedPCConsole", "Sample.upk")));
        Assert.False(File.Exists(Path.Combine(game1, "ChaosGame", "CookedPCConsole", "AddedOnly.upk")));
        Assert.Contains("MaxFPS=60", File.ReadAllText(Path.Combine(game1, "ChaosGame", "Config", "DefaultEngine.ini")));
        Assert.False(Directory.Exists(Path.Combine(game1, ".tempest", "v2")));

        // Manifest serves the modded content cleanly.
        var targets1 = V3Resolver.ReadManifestTargets(game1);
        Assert.Equal("V2-MODDED-UPK", File.ReadAllText(targets1["ChaosGame/CookedPCConsole/Sample.upk"]));
        Assert.Equal("V2-ADDED-FILE", File.ReadAllText(targets1["ChaosGame/CookedPCConsole/AddedOnly.upk"]));
        Assert.Contains("MaxFPS=120", File.ReadAllText(targets1["ChaosGame/Config/DefaultEngine.ini"]));

        // Migrate instance 2 -> reuses the same store entry!
        var mig2 = await ModV3Migrator.MigrateAsync(game2);
        Assert.True(mig2.Success, mig2.Message);
        Assert.Equal(1, mig2.MigratedCount);
        Assert.Equal(1, mig2.ReusedFromStoreCount);
        Assert.Equal("PRISTINE-SAMPLE-UPK", File.ReadAllText(Path.Combine(game2, "ChaosGame", "CookedPCConsole", "Sample.upk")));
    }

    [Fact]
    public async Task MigrateV2ToV3_AdoptsAlreadyBuiltDeltaOutput_AndSkipsRebuild()
    {
        var game = CreateGameDir("mig-adopt");
        var rel = "ChaosGame/CookedPCConsole/Sample.upk";
        var gameFile = Path.Combine(game, rel);
        var backupFile = Path.Combine(game, ".tempest", "v2", "backup", rel);
        var modDir = TempestPathUtility.GetLocalV2ModDirectory(game, "delta-mod");
        var deltaFile = Path.Combine(modDir, "deltas", rel + ".tdelta");

        Directory.CreateDirectory(Path.GetDirectoryName(backupFile)!);
        Directory.CreateDirectory(Path.GetDirectoryName(deltaFile)!);

        var pristineBytes = Encoding.UTF8.GetBytes("PRISTINE-SAMPLE-UPK");
        var builtBytes = Encoding.UTF8.GetBytes("ALREADY-BUILT-V2-DELTA-OUTPUT");
        var deltaBytes = Encoding.UTF8.GetBytes("FAKE-TDELTA-BYTES");

        // Write pristine backup, already-built output in game dir, and delta in V2 mod dir.
        File.WriteAllBytes(backupFile, pristineBytes);
        File.WriteAllBytes(gameFile, builtBytes);
        File.WriteAllBytes(deltaFile, deltaBytes);

        var mod = new ModRecord
        {
            Id = "delta-mod",
            Name = "Delta Mod",
            Version = "1.0.0",
            Kind = "V2",
            Enabled = true,
            InstalledAt = new DateTime(2026, 1, 1, 0, 0, 0, DateTimeKind.Utc),
            DeltaFiles = [gameFile],
        };
        ModCommands.SaveMetadata(game, [mod]);

        // Record matching V2 deltas.json state + stamps so adoption verifies cleanly.
        var backupInfo = new FileInfo(backupFile);
        var gameInfo = new FileInfo(gameFile);
        var backupHash = Convert.ToHexStringLower(SHA256.HashData(pristineBytes));
        var builtHash = Convert.ToHexStringLower(SHA256.HashData(builtBytes));
        var deltaHash = Convert.ToHexStringLower(SHA256.HashData(deltaBytes));
        var stackHash = DeltaResolver.StackHashFromHashes($"pristine:{backupHash}", [(mod, deltaHash)]);

        var v2State = new Dictionary<string, DeltaResolver.ResolvedFile>(StringComparer.OrdinalIgnoreCase)
        {
            [rel] = new DeltaResolver.ResolvedFile
            {
                Stack = stackHash,
                Output = builtHash,
                Stamps = new Dictionary<string, DeltaResolver.FileStamp>(StringComparer.OrdinalIgnoreCase)
                {
                    [backupFile] = new DeltaResolver.FileStamp { Length = backupInfo.Length, Modified = backupInfo.LastWriteTimeUtc.Ticks, Hash = backupHash },
                    [gameFile] = new DeltaResolver.FileStamp { Length = gameInfo.Length, Modified = gameInfo.LastWriteTimeUtc.Ticks, Hash = builtHash },
                },
            }
        };
        DeltaResolver.SaveState(game, v2State);

        var mig = await ModV3Migrator.MigrateAsync(game);
        Assert.True(mig.Success, mig.Message);
        Assert.Contains("1 delta file(s) adopted", mig.Message);

        // Pristine game file restored, V2 folder gone, no .tempest/v3/resolved/, cached file holds the adopted bytes!
        Assert.Equal(pristineBytes, File.ReadAllBytes(gameFile));
        Assert.False(Directory.Exists(Path.Combine(game, ".tempest", "v2")));
        Assert.False(Directory.Exists(Path.Combine(game, ".tempest", "v3", "resolved")));

        var targets = V3Resolver.ReadManifestTargets(game);
        Assert.True(targets.ContainsKey(rel));
        Assert.True(targets[rel].StartsWith(TempestPathUtility.GetGlobalV3CacheDirectory(), StringComparison.OrdinalIgnoreCase));
        Assert.Equal(builtBytes, File.ReadAllBytes(targets[rel]));

        // Subsequent V3 resolve hits state.json cache with 0 rebuilds!
        var followUp = await V3Resolver.ResolveAsync(game);
        Assert.Empty(followUp.Errors);
        Assert.Equal(0, followUp.Rebuilt);
        Assert.Equal(1, followUp.Cached);
    }

    private async Task<ModRecord> InstallV3(string game, string package, string? priority = null)
    {
        using var lk = new ModLock(game);
        var result = await ModCommands.InstallOneAsync(game, package, false, false, false, lk, installer: new ModV3Installer(), priority: priority);
        Assert.True(result.Success, result.Message);
        return result.Mod!;
    }

    private static string GameText(string game, string relative) => File.ReadAllText(Path.Combine(game, relative));

    [Fact]
    public async Task Downgrade_PutsModsInTheGameFolder_AndRemovingThemRestoresIt()
    {
        var game = CreateGameDir("down");
        const string sample = "ChaosGame/CookedPCConsole/Sample.upk", added = "ChaosGame/CookedPCConsole/Added.upk", ini = "ChaosGame/Config/DefaultEngine.ini";
        var mod = await InstallV3(game, CreateModPackage("down.tempest", "down-mod", "Down Mod", "1.0.0", new()
        {
            [$"files/{sample}"] = Encoding.UTF8.GetBytes("MODDED"),
            [$"files/{added}"] = Encoding.UTF8.GetBytes("ADDED"),
            [$"files/{ini}"] = Encoding.UTF8.GetBytes("[Engine.Engine]\nMaxFPS=120\n"),
        }));
        var storeDir = mod.StorePath;
        Assert.Equal("PRISTINE-SAMPLE-UPK", GameText(game, sample));

        var result = await ModV3Downgrader.DowngradeAsync(game);

        Assert.True(result.Success, result.Message);
        Assert.Equal(1, result.MigratedCount);
        Assert.Equal("v2", ModV3Migrator.GetStatus(game).Mode);
        Assert.False(V3Resolver.HasActiveManifest(game));
        Assert.Equal("MODDED", GameText(game, sample));
        Assert.Equal("ADDED", GameText(game, added));
        Assert.Contains("MaxFPS=120", GameText(game, ini));
        Assert.False(Directory.Exists(storeDir));

        var record = ModCommands.LoadMetadata(game).Single();
        Assert.True(record.Enabled);
        Assert.Null(await ModIntegrity.VerifyInstalledAsync(game, record, null, ModIntegrity.GameFileOwners(game, [record])));
        await new ModV2Installer().RemoveAsync(game, record);
        Assert.Equal("PRISTINE-SAMPLE-UPK", GameText(game, sample));
        Assert.False(File.Exists(Path.Combine(game, added)));
        Assert.Contains("MaxFPS=60", GameText(game, ini));
    }

    [Fact]
    public async Task Downgrade_KeepsADisabledModDisabled_AndItCanBeEnabledLater()
    {
        var game = CreateGameDir("down-off");
        const string sample = "ChaosGame/CookedPCConsole/Sample.upk";
        await InstallV3(game, CreateModPackage("off.tempest", "off-mod", "Off Mod", "1.0.0", new() { [$"files/{sample}"] = Encoding.UTF8.GetBytes("MODDED") }));
        var mods = ModCommands.LoadMetadata(game);
        mods[0].Enabled = false;
        ModCommands.SaveMetadata(game, mods);

        Assert.True((await ModV3Downgrader.DowngradeAsync(game)).Success);

        var record = ModCommands.LoadMetadata(game).Single();
        Assert.False(record.Enabled);
        Assert.Equal("PRISTINE-SAMPLE-UPK", GameText(game, sample));
        await new ModV2Installer().EnableAsync(game, record);
        Assert.Equal("MODDED", GameText(game, sample));
        await new ModV2Installer().DisableAsync(game, record);
        Assert.Equal("PRISTINE-SAMPLE-UPK", GameText(game, sample));
    }

    [Fact]
    public async Task Downgrade_RefusesModsThatOnlyV3CanCombine_AndChangesNothing()
    {
        var game = CreateGameDir("down-conflict");
        const string sample = "ChaosGame/CookedPCConsole/Sample.upk";
        await InstallV3(game, CreateModPackage("a.tempest", "a-mod", "A Mod", "1.0.0", new() { [$"files/{sample}"] = Encoding.UTF8.GetBytes("A") }));
        await InstallV3(game, CreateModPackage("b.tempest", "b-mod", "B Mod", "1.0.0", new() { [$"files/{sample}"] = Encoding.UTF8.GetBytes("B") }), priority: "above");

        var result = await ModV3Downgrader.DowngradeAsync(game);

        Assert.False(result.Success);
        Assert.Contains("A Mod", result.Message);
        Assert.Contains("B Mod", result.Message);
        Assert.Equal("v3", ModV3Migrator.GetStatus(game).Mode);
        Assert.Equal("PRISTINE-SAMPLE-UPK", GameText(game, sample));
        Assert.False(Directory.Exists(Path.Combine(game, ".tempest", "v2")));
    }

    [Fact]
    public async Task Downgrade_RefusesJsonPatches_WhichV2CannotApply()
    {
        var game = CreateGameDir("down-json");
        await InstallV3(game, CreateModPackage("j.tempest", "j-mod", "J Mod", "1.0.0", new() { ["files/ChaosGame/Config/settings.jsonpatch"] = Encoding.UTF8.GetBytes("{\"a\":2}") }));
        var result = await ModV3Downgrader.DowngradeAsync(game);
        Assert.False(result.Success);
        Assert.Contains("J Mod", result.Message);
        Assert.Equal("v3", ModV3Migrator.GetStatus(game).Mode);
    }

    [Fact]
    public async Task Downgrade_RollsBackWhenAGameFileCannotBeBuilt()
    {
        var game = CreateGameDir("down-fail");
        const string sample = "ChaosGame/CookedPCConsole/Sample.upk", owned = "ChaosGame/CookedPCConsole/Owned.upk";
        File.WriteAllText(Path.Combine(game, owned), "PRISTINE-OWNED");
        var mod = await InstallV3(game, CreateModPackage("f.tempest", "f-mod", "F Mod", "1.0.0", new() { [$"files/{owned}"] = Encoding.UTF8.GetBytes("MODDED") }));
        // A delta that cannot be applied, so building the game file fails after the others were written.
        var delta = Path.Combine(mod.StorePath, "deltas", sample + ".tdelta");
        Directory.CreateDirectory(Path.GetDirectoryName(delta)!);
        File.WriteAllText(delta, "NOT-A-DELTA");

        var result = await ModV3Downgrader.DowngradeAsync(game);

        Assert.False(result.Success);
        Assert.Contains("nothing was changed", result.Message);
        Assert.Equal("v3", ModV3Migrator.GetStatus(game).Mode);
        Assert.True(V3Resolver.HasActiveManifest(game));
        Assert.True(Directory.Exists(mod.StorePath));
        Assert.Equal("PRISTINE-OWNED", GameText(game, owned));
        Assert.Equal("PRISTINE-SAMPLE-UPK", GameText(game, sample));
        Assert.False(Directory.Exists(TempestPathUtility.GetLocalV2ModDirectory(game, "f-mod")));
        Assert.False(File.Exists(TempestPathUtility.GetLocalV2BackupPath(game, owned)));
    }

    [Theory]
    [InlineData(null, false, false, true, true)]   // clean instance
    [InlineData(null, false, false, false, false)] // the modloader is missing
    [InlineData(null, true, false, true, false)]   // V2 mods not migrated yet
    [InlineData(null, false, true, false, true)]   // stays V3 rather than mixing both
    [InlineData("v2", false, true, true, false)]
    [InlineData("v3", true, false, false, true)]
    public void InstallsAsV3_OnlyWhereItCanLoad(string? loader, bool hasV2, bool hasV3, bool modLoader, bool expected) =>
        Assert.Equal(expected, ModCommands.InstallsAsV3(loader, hasV2, hasV3, modLoader));

    [Theory]
    [InlineData(true, false, true, null)]
    [InlineData(false, false, false, null)] // nothing to redirect
    [InlineData(true, false, false, "missing")]
    [InlineData(true, true, true, "disabled")]
    public void Launch_SaysWhyModsWillNotLoad(bool activeManifest, bool noDlls, bool dllExists, string? expected) =>
        Assert.Equal(expected, Tempest.CLI.Launcher.ModLoader.NotLoadedReason(activeManifest, noDlls, dllExists));

    [Fact]
    public async Task StoreEnsureFromDirectory_ReturnsFileHashes_AndBatchRefs()
    {
        var src = Path.Combine(_root, "hash-mod");
        Directory.CreateDirectory(Path.Combine(src, "deltas", "ChaosGame"));
        var content = Encoding.UTF8.GetBytes("HELLO-STORE-HASH");
        var file = Path.Combine(src, "deltas", "ChaosGame", "Test.upk.tdelta");
        File.WriteAllBytes(file, content);

        var s1 = await ModStore.EnsureFromDirectoryAsync(src, "hash-mod");
        Assert.False(s1.Reused);
        Assert.NotNull(s1.FileHashes);
        Assert.Equal(
            Convert.ToHexStringLower(SHA256.HashData(content)),
            s1.FileHashes!["deltas/ChaosGame/Test.upk.tdelta"].Sha256);

        var s2 = await ModStore.EnsureFromDirectoryAsync(src, "hash-mod");
        Assert.True(s2.Reused);
        Assert.NotNull(s2.FileHashes);
        Assert.Equal(s1.StoreKey, s2.StoreKey);

        var game = CreateGameDir("batch-refs");
        await ModStore.AddReferencesAsync([s1.StoreKey, s2.StoreKey], game);
        var refsJson = File.ReadAllText(Path.Combine(_storeDir, "refs.json"));
        Assert.Contains(s1.StoreKey, refsJson);
    }

    [Fact]
    public async Task V3Conflict_PriorityAboveAndBelow_KeepsBothModsAndRespectsWinner()
    {
        var game = CreateGameDir("v3-priority");
        var modA = CreateModPackage("prio-a.tempest", "mod-a", "Mod A", "1.0.0", new()
        {
            ["files/ChaosGame/CookedPCConsole/Sample.upk"] = Encoding.UTF8.GetBytes("FROM-A"),
        });
        var modB = CreateModPackage("prio-b.tempest", "mod-b", "Mod B", "1.0.0", new()
        {
            ["files/ChaosGame/CookedPCConsole/Sample.upk"] = Encoding.UTF8.GetBytes("FROM-B"),
        });
        var modC = CreateModPackage("prio-c.tempest", "mod-c", "Mod C", "1.0.0", new()
        {
            ["files/ChaosGame/CookedPCConsole/Sample.upk"] = Encoding.UTF8.GetBytes("FROM-C"),
        });

        using (var lk = new ModLock(game))
        {
            Assert.True((await ModCommands.InstallOneAsync(game, modA, false, false, false, lk, installer: new ModV3Installer())).Success);

            // Conflict reports SupportsPriority = true on V3.
            var conflict = await ModCommands.InstallOneAsync(game, modB, false, false, false, lk, installer: new ModV3Installer());
            Assert.False(conflict.Success);
            Assert.True(conflict.Conflict);
            Assert.True(conflict.SupportsPriority);

            // Install Mod B with priority=above -> Mod B wins, both stay installed.
            var resB = await ModCommands.InstallOneAsync(game, modB, false, false, false, lk, installer: new ModV3Installer(), priority: "above");
            Assert.True(resB.Success, resB.Message);

            var listAfterB = ModCommands.LoadMetadata(game);
            Assert.Equal(["mod-b", "mod-a"], listAfterB.Select(m => m.Id).ToArray());
            var targetsAfterB = V3Resolver.ReadManifestTargets(game);
            Assert.Equal("FROM-B", File.ReadAllText(targetsAfterB["ChaosGame/CookedPCConsole/Sample.upk"]));

            // Install Mod C with priority=below -> Mod C goes below Mod B & A, Mod B still wins.
            var resC = await ModCommands.InstallOneAsync(game, modC, false, false, false, lk, installer: new ModV3Installer(), priority: "below");
            Assert.True(resC.Success, resC.Message);

            var listAfterC = ModCommands.LoadMetadata(game);
            Assert.Equal(["mod-b", "mod-a", "mod-c"], listAfterC.Select(m => m.Id).ToArray());
            var targetsAfterC = V3Resolver.ReadManifestTargets(game);
            Assert.Equal("FROM-B", File.ReadAllText(targetsAfterC["ChaosGame/CookedPCConsole/Sample.upk"]));
        }
    }

    [Fact]
    public async Task V3Reorder_UpdatesLoadOrderAndFlipsManifestWinner()
    {
        var game = CreateGameDir("v3-reorder");
        var modA = CreateModPackage("ord-a.tempest", "mod-a", "Mod A", "1.0.0", new()
        {
            ["files/ChaosGame/CookedPCConsole/Sample.upk"] = Encoding.UTF8.GetBytes("FROM-A"),
        });
        var modB = CreateModPackage("ord-b.tempest", "mod-b", "Mod B", "1.0.0", new()
        {
            ["files/ChaosGame/CookedPCConsole/Sample.upk"] = Encoding.UTF8.GetBytes("FROM-B"),
        });

        using (var lk = new ModLock(game))
        {
            Assert.True((await ModCommands.InstallOneAsync(game, modA, false, false, false, lk, installer: new ModV3Installer())).Success);
            Assert.True((await ModCommands.InstallOneAsync(game, modB, false, false, false, lk, installer: new ModV3Installer(), priority: "below")).Success);
        }

        Assert.Equal("FROM-A", File.ReadAllText(V3Resolver.ReadManifestTargets(game)["ChaosGame/CookedPCConsole/Sample.upk"]));

        var cmds = new ModCommands();
        var rc = await cmds.Reorder(game, "mod-b,mod-a", json: true);
        Assert.Equal(0, rc);

        var after = ModCommands.LoadMetadata(game);
        Assert.Equal(["mod-b", "mod-a"], after.Select(m => m.Id).ToArray());
        Assert.Equal(0, after[0].LoadOrder);
        Assert.Equal(1, after[1].LoadOrder);
        Assert.Equal("FROM-B", File.ReadAllText(V3Resolver.ReadManifestTargets(game)["ChaosGame/CookedPCConsole/Sample.upk"]));
    }

    [Fact]
    public async Task V3Install_ChecksumMismatch_FailsWithoutTouchingStoreOrExistingMods()
    {
        var game = CreateGameDir("v3-bad-checksum");
        var goodPkg = CreateModPackage("good.tempest", "good-mod", "Good Mod", "1.0.0", new()
        {
            ["files/ChaosGame/CookedPCConsole/Sample.upk"] = Encoding.UTF8.GetBytes("GOOD-DATA"),
        });

        using (var lk = new ModLock(game))
        {
            var rGood = await ModCommands.InstallOneAsync(game, goodPkg, false, false, false, lk, installer: new ModV3Installer());
            Assert.True(rGood.Success, rGood.Message);
        }

        // Create a package with a deliberately mismatched CHECKSUMS entry.
        var badPkg = CreateModPackage("bad.tempest", "bad-mod", "Bad Mod", "1.0.0", new()
        {
            ["files/ChaosGame/CookedPCConsole/Bad.upk"] = Encoding.UTF8.GetBytes("ACTUAL-BYTES"),
        }, withChecksums: false);
        using (var fs = new FileStream(badPkg, FileMode.Open, FileAccess.ReadWrite))
        using (var zip = new ZipArchive(fs, ZipArchiveMode.Update))
        {
            string manifestHash;
            using (var ms = zip.GetEntry("manifest.toml")!.Open())
                manifestHash = Convert.ToHexStringLower(SHA256.HashData(ms));
            var ce = zip.CreateEntry(ModSigning.ChecksumsName);
            using var cs = ce.Open();
            cs.Write(Encoding.UTF8.GetBytes(
                $"{manifestHash} manifest.toml\n{new string('0', 64)} files/ChaosGame/CookedPCConsole/Bad.upk\n"));
        }

        using (var lk = new ModLock(game))
        {
            var rBad = await ModCommands.InstallOneAsync(game, badPkg, false, false, false, lk, installer: new ModV3Installer());
            Assert.False(rBad.Success);
            Assert.Contains("checksum mismatch", rBad.Message, StringComparison.OrdinalIgnoreCase);
        }

        Assert.False(Directory.Exists(Path.Combine(_storeDir, "bad-mod")));
        var mods = ModCommands.LoadMetadata(game);
        Assert.Single(mods);
        Assert.Equal("good-mod", mods[0].Id);
    }

    [Fact]
    public async Task StoreEnsureFromFile_ReusesZeroWrite_AndRejectsTamperedArchive()
    {
        var pkg = CreateModPackage("reuse.tempest", "reuse-mod", "Reuse Mod", "1.0.0", new()
        {
            ["files/ChaosGame/CookedPCConsole/One.upk"] = Encoding.UTF8.GetBytes("PAYLOAD-ONE"),
            ["files/ChaosGame/CookedPCConsole/Two.upk"] = Encoding.UTF8.GetBytes("PAYLOAD-TWO"),
        });

        var expected = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        using (var zip = ZipFile.OpenRead(pkg))
        {
            var entry = zip.GetEntry(ModSigning.ChecksumsName)!;
            using var reader = new StreamReader(entry.Open(), Encoding.UTF8);
            foreach (var line in (await reader.ReadToEndAsync()).Split('\n', StringSplitOptions.RemoveEmptyEntries))
            {
                var parts = line.Trim().Split(' ', 2);
                expected[parts[1]] = parts[0];
            }
        }

        var first = await ModStore.EnsureFromFileAsync(pkg, "reuse-mod", expected);
        Assert.False(first.Reused);
        Assert.True(File.Exists(Path.Combine(first.StoreDir, ModStore.CompleteMarker)));

        var second = await ModStore.EnsureFromFileAsync(pkg, "reuse-mod", expected);
        Assert.True(second.Reused);
        Assert.Equal(first.StoreKey, second.StoreKey);

        // Tamper with one file inside a copy of the archive while keeping the old CHECKSUMS.
        var tamperedPkg = Path.Combine(_root, "reuse-tampered.tempest");
        File.Copy(pkg, tamperedPkg);
        using (var fs = new FileStream(tamperedPkg, FileMode.Open, FileAccess.ReadWrite))
        using (var zip = new ZipArchive(fs, ZipArchiveMode.Update))
        {
            zip.GetEntry("files/ChaosGame/CookedPCConsole/One.upk")!.Delete();
            var e = zip.CreateEntry("files/ChaosGame/CookedPCConsole/One.upk");
            using var s = e.Open();
            s.Write(Encoding.UTF8.GetBytes("TAMPERED!!!"));
        }

        await Assert.ThrowsAnyAsync<Exception>(() => ModStore.EnsureFromFileAsync(tamperedPkg, "reuse-mod", expected));
    }

    [Fact]
    public async Task MigrateV2ToV3_MissingDir_RecoversFromVerifiedOriginalPath()
    {
        var game = CreateGameDir("game-migrate-recover");
        var pkg = CreateModPackage("recover.tempest", "recover-mod", "Recover Mod", "1.0.0", new()
        {
            ["scripts/core.lua"] = Encoding.UTF8.GetBytes("return true"),
        });
        string pkgHash;
        await using (var fs = File.OpenRead(pkg))
            pkgHash = Convert.ToHexStringLower(await SHA256.HashDataAsync(fs));

        ModCommands.SaveMetadata(game,
        [
            new ModRecord
            {
                Id = "recover-mod",
                Name = "Recover Mod",
                Version = "1.0.0",
                Enabled = true,
                Kind = "V2",
                Loader = "",
                OriginalPath = pkg,
                PackageHash = pkgHash,
                MetadataVersion = 3,
            },
        ]);

        var mig = await ModV3Migrator.MigrateAsync(game);
        Assert.True(mig.Success, mig.Message);
        Assert.Equal(1, mig.MigratedCount);
        Assert.Equal("v3", ModV3Migrator.GetStatus(game).Mode);

        var mod = Assert.Single(ModCommands.LoadMetadata(game));
        Assert.True(mod.IsV3);
        Assert.NotEmpty(mod.StoreKey);
        Assert.True(File.Exists(Path.Combine(mod.StorePath, "scripts", "core.lua")));
    }

    [Fact]
    public async Task MigrateV2ToV3_MissingDir_WithoutMatchingPackage_IncludesWarningInMessage()
    {
        var game = CreateGameDir("game-migrate-missing");
        ModCommands.SaveMetadata(game,
        [
            new ModRecord
            {
                Id = "missing-mod",
                Name = "Missing Mod",
                Version = "1.0.0",
                Enabled = true,
                Kind = "V2",
                Loader = "",
                OriginalPath = Path.Combine(_root, "does-not-exist.tempest"),
                PackageHash = "deadbeef",
                MetadataVersion = 3,
            },
        ]);

        var mig = await ModV3Migrator.MigrateAsync(game);
        Assert.False(mig.Success);
        Assert.Single(mig.Warnings);
        Assert.Contains("No V2 mod directories could be migrated.", mig.Message);
        Assert.Contains("Missing Mod", mig.Message);
        Assert.Contains("missing", mig.Message, StringComparison.OrdinalIgnoreCase);
    }

    /// <summary>What a Tempest from before V3 leaves of the records: it saves mods.json without the fields it does not know.</summary>
    private static void SaveAsBeforeV3(string game)
    {
        var mods = ModCommands.LoadMetadata(game);
        foreach (var mod in mods)
        {
            mod.Loader = mod.StoreKey = mod.StorePath = "";
            mod.LoadOrder = null;
        }
        ModCommands.SaveMetadata(game, mods);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task MigrateV2ToV3_RecordsLostTheirStoreKey_FindsTheVersionInTheStore(bool withChecksums)
    {
        const string sample = "ChaosGame/CookedPCConsole/Sample.upk";
        var game = CreateGameDir("lost-key");
        var other = CreateGameDir("lost-key-other");
        string Package(string version) => CreateModPackage($"lost-{version}.tempest", "lost-mod", "Lost Mod", version,
            new() { [$"files/{sample}"] = Encoding.UTF8.GetBytes($"MODDED-{version}") }, withChecksums);
        var package = Package("1.0.0");
        // Another version, in the store for another game, must not be taken for this one.
        await InstallV3(other, Package("2.0.0"));
        var storeKey = (await InstallV3(game, package)).StoreKey;
        SaveAsBeforeV3(game);
        File.Delete(package);
        Assert.Equal("v2", ModV3Migrator.GetStatus(game).Mode);

        var result = await ModV3Migrator.MigrateAsync(game);

        Assert.True(result.Success, result.Message);
        Assert.Empty(result.Warnings);
        var mod = Assert.Single(ModCommands.LoadMetadata(game));
        Assert.True(mod.IsV3);
        Assert.Equal(storeKey, mod.StoreKey);
        Assert.Equal("MODDED-1.0.0", File.ReadAllText(V3Resolver.ReadManifestTargets(game)[sample]));
        Assert.Equal("PRISTINE-SAMPLE-UPK", GameText(game, sample));
    }

    [Fact]
    public async Task MigrateV2ToV3_ChangedStoreFiles_AreNotTaken_AndTheMessageSaysWhatWasSkipped()
    {
        var game = CreateGameDir("lost-key-changed");
        string Package(string id, string file) => CreateModPackage($"{id}.tempest", id, id, "1.0.0",
            new() { [$"files/ChaosGame/CookedPCConsole/{file}"] = Encoding.UTF8.GetBytes("MODDED") });
        var changed = Package("changed-mod", "Changed.upk");
        var stored = await InstallV3(game, changed);
        await InstallV3(game, Package("fine-mod", "Fine.upk"));
        SaveAsBeforeV3(game);
        File.Delete(changed);
        File.WriteAllText(Path.Combine(stored.StorePath, "files", "ChaosGame", "CookedPCConsole", "Changed.upk"), "SOMETHING ELSE");

        var result = await ModV3Migrator.MigrateAsync(game);

        Assert.True(result.Success, result.Message);
        Assert.Equal(1, result.MigratedCount);
        Assert.Contains("changed-mod", result.Message);
        Assert.False(ModCommands.LoadMetadata(game).Single(m => m.Id == "changed-mod").IsV3);
    }

    [Fact]
    public async Task ModsOfANewerTempest_AreListedButNotChanged()
    {
        var game = CreateGameDir("newer");
        const string sample = "ChaosGame/CookedPCConsole/Sample.upk";
        var path = ModCommands.GetMetadataPath(game);
        var records = $$"""[{"Id":"next","Name":"Next","Kind":"V2","MetadataVersion":{{ModRecord.CurrentMetadataVersion + 1}},"Loader":"V4","Unknown":1}]""";
        File.WriteAllText(path, records);
        var package = CreateModPackage("late.tempest", "late", "Late", "1.0.0", new() { [$"files/{sample}"] = Encoding.UTF8.GetBytes("MODDED") });

        foreach (IModInstaller installer in new IModInstaller[] { new ModV2Installer(), new ModV3Installer() })
        {
            string message;
            using var modLock = new ModLock(game);
            try { message = (await ModCommands.InstallOneAsync(game, package, true, true, false, modLock, installer: installer)).Message; }
            catch (Exception ex) { message = ex.Message; }
            Assert.Contains("newer Tempest", message);
        }
        await Assert.ThrowsAsync<NewerModFormatException>(() => ModV3Migrator.MigrateAsync(game));

        Assert.Equal(records, File.ReadAllText(path));
        Assert.Equal("PRISTINE-SAMPLE-UPK", GameText(game, sample));
        Assert.Equal("next", Assert.Single(ModCommands.LoadMetadata(game)).Id);
        // The refused change let go of the lock.
        using (await ModLock.AcquireAsync(game, readOnly: true)) { }
    }

    private const string SampleUpk = "ChaosGame/CookedPCConsole/Sample.upk";

    private string SampleMod(string id, string content) =>
        CreateModPackage($"{id}.tempest", id, id, "1.0.0", new() { [$"files/{SampleUpk}"] = Encoding.UTF8.GetBytes(content) });

    [Fact]
    public async Task Instances_OfOneGameFolder_KeepTheirOwnMods()
    {
        var game = CreateGameDir("shared");
        var shared = await InstallV3(game, SampleMod("shared-mod", "SHARED"));

        var other = await GameInstances.AddAsync(game);
        Assert.Equal([other], GameInstances.List(game));
        Assert.Equal("shared-mod", Assert.Single(ModCommands.LoadMetadata(other)).Id);
        await new ModCommands().Disable(other, "shared-mod", json: true);
        await InstallV3(other, SampleMod("other-mod", "OTHER"), priority: "above");

        Assert.True(Assert.Single(ModCommands.LoadMetadata(game)).Enabled);
        Assert.Equal("SHARED", File.ReadAllText(V3Resolver.ReadManifestTargets(game)[SampleUpk]));
        Assert.Equal("OTHER", File.ReadAllText(V3Resolver.ReadManifestTargets(other)[SampleUpk]));
        Assert.Equal("PRISTINE-SAMPLE-UPK", GameText(game, SampleUpk));

        // The first instance no longer needs the mod, the other one still does.
        await new ModCommands().Remove(game, "shared-mod", json: true);
        Assert.True(Directory.Exists(shared.StorePath));
        await GameInstances.RemoveAsync(other);
        Assert.False(Directory.Exists(shared.StorePath));
        Assert.False(Directory.Exists(other));
        Assert.True(File.Exists(Path.Combine(game, SampleUpk)));
        await Assert.ThrowsAsync<InvalidOperationException>(() => GameInstances.RemoveAsync(game));
    }

    [Fact]
    public async Task Instances_OfOneGameFolder_RefuseWhatWouldChangeItsFiles()
    {
        var game = CreateGameDir("v3-only");
        var package = SampleMod("some-mod", "MODDED");
        using (var modLock = new ModLock(game))
            Assert.True((await ModCommands.InstallOneAsync(game, package, false, false, false, modLock, installer: new ModV2Installer())).Success);
        await Assert.ThrowsAsync<InvalidOperationException>(() => GameInstances.AddAsync(game));

        Assert.True((await ModV3Migrator.MigrateAsync(game)).Success);
        var other = await GameInstances.AddAsync(game, empty: true);
        Assert.Empty(ModCommands.LoadMetadata(other));
        foreach (var instance in new[] { game, other })
        {
            using (var modLock = new ModLock(instance))
                await Assert.ThrowsAsync<InvalidOperationException>(() => ModCommands.InstallOneAsync(instance, package, true, false, false, modLock, installer: new ModV2Installer()));
            Assert.False((await ModV3Downgrader.DowngradeAsync(instance)).Success);
        }
        Assert.Equal("PRISTINE-SAMPLE-UPK", GameText(game, SampleUpk));

        await GameInstances.RemoveAsync(other);
        Assert.True((await ModV3Downgrader.DowngradeAsync(game)).Success);
    }

    [Fact]
    public async Task Launch_GivesTheGameTheModsOfItsInstance()
    {
        if (!OperatingSystem.IsWindows() || !ModLoader.IsAvailable) return;
        var game = CreateGameDir("launch");
        // Prints files instead of running the game.
        File.Copy(Path.Combine(Environment.SystemDirectory, "cmd.exe"), Path.Combine(game, "Binaries", "Win64", "Paladins.exe"));
        await InstallV3(game, SampleMod("first-mod", "FIRST"));
        var other = await GameInstances.AddAsync(game, empty: true);
        await InstallV3(other, SampleMod("second-mod", "SECOND"));

        foreach (var (instance, id, content) in new[] { (game, "first-mod", "FIRST"), (other, "second-mod", "SECOND") })
        {
            var output = Path.Combine(_root, $"{id}.txt");
            string[] args = ["/c", "type", Path.Combine(game, ".tempest", "mods", "mods.json"), Path.Combine(game, SampleUpk).Replace('/', '\\'), ">", output];
            using var process = await LauncherCommands.LaunchGame(instance, args, noDefaultArgs: true, noFastStartup: true);
            await process.WaitForExitAsync();

            var seen = File.ReadAllText(output);
            Assert.EndsWith(content, seen.TrimEnd());
            Assert.Contains($"\"Id\":\"{id}\"", seen);
        }
    }
}
