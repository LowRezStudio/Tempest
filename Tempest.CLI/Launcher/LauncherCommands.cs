using System.Diagnostics;
using ConsoleAppFramework;
using Tempest.CLI.Extensions;
using Tempest.CLI.Mods;

namespace Tempest.CLI.Launcher;

internal class LauncherCommands
{
    public async Task Launch([Argument] string path, ConsoleAppContext context, bool noDefaultArgs = false, string? platform = null, string? game = null, string[]? dll = null, string? homedir = null, bool gamescope = false, string? gamescopeArgs = "-f --force-grab-cursor", bool steamRuntime = false, bool noOpenSslFix = false, bool noDlls = false, bool noFastStartup = false)
    {
        var args = context.EscapedArguments.ToArray();
        await using var diagnostics = Environment.GetEnvironmentVariable("TEMPEST_CRASH_DIAGNOSTICS") == "1" ? new GameDiagnostics() : null;
        var process = await LaunchGame(path, args, noDefaultArgs, platform, game, dll, false, homedir, gamescope, gamescopeArgs, steamRuntime, !noOpenSslFix, noDlls, diagnostics, noFastStartup);

        // Proton (and gamescope) wrappers can outlive the game itself. The launcher only marks
        // the game as stopped when this process exits, so on Linux watch the real game process and
        // tear the wine tree down as soon as it disappears instead of waiting on the wrapper.
        if (!OperatingSystem.IsWindows())
        {
            var env = process.StartInfo.EnvironmentVariables;
            var nativePath = env.ContainsKey("NATIVE_FILENAME") ? env["NATIVE_FILENAME"] : null;
            var nativeFilename = Path.GetFileName(nativePath);
            if (!string.IsNullOrEmpty(nativeFilename))
            {
                int gamePid = 0;
                // Wait for the game process to start and obtain its PID
                for (int i = 0; i < 90 && !process.HasExited; i++)
                {
                    gamePid = await WineExtensions.GetProcessId(nativeFilename);
                    if (gamePid > 0) break;
                    await Task.Delay(TimeSpan.FromSeconds(1));
                }

                if (gamePid > 0)
                {
                    var wrapperExited = process.WaitForExitAsync();
                    while (true)
                    {
                        await Task.WhenAny(wrapperExited, Task.Delay(TimeSpan.FromSeconds(1)));
                        if (!await WineExtensions.IsWinePidAlive(gamePid))
                        {
                            await WineExtensions.KillProcessTree(process, sweepPrefix: false);
                            break;
                        }
                        if (process.HasExited)
                        {
                            // Stopped from the launcher. Proton's steam.exe starts the game with CreateProcess,
                            // which Wine forks out of the wrapper's process tree, so killing the wrapper missed it.
                            await WineExtensions.KillWinePid(gamePid);
                            break;
                        }
                    }
                }
            }
        }

        await process.WaitForExitAsync();
        // The launcher tells a crash from a normal exit with this.
        Environment.ExitCode = process.ExitCode;

        // The game is gone. A Wine prefix can host other windows of the same instance, so only
        // stop this launch's process tree instead of sweeping the whole prefix.
        await WineExtensions.KillProcessTree(process, sweepPrefix: false);
        if (OperatingSystem.IsLinux()) WineExtensions.ClearIdleProtonPrefix(process);
    }
    public static async Task<Process> LaunchGame(string path, string[] args, bool noDefaultArgs = false,
                                                 string? platform = null, string? game = null, string[]? dll = null,
                                                 bool isServer = false, string? homedir = null, bool gamescope = false, string? gamescopeArgs = "-f --force-grab-cursor", bool steamRuntime = false, bool enableOpenSslFix = true, bool noDlls = false, GameDiagnostics? diagnostics = null, bool noFastStartup = false)
    {
        if (isServer) gamescope = false;

        // Before the game reads any mod file: mods signed with a since-revoked key are switched off,
        // and mods whose files were changed after install are re-verified against their signed CHECKSUMS.
        await ModCommands.DisableRevokedModsAsync(path);
        await ModIntegrity.VerifyAtLaunchAsync(path);
        ModDependencies.WarnAtLaunch(path);
        // Files mods change through deltas are rebuilt from the enabled set when it changed
        // (a mod disabled just now, a game file replaced since); a size and write-time check otherwise.
        var resolvedGameForLaunch = GameFolderResolver.Resolve(path);
        var modsRoot = GameInstances.ModsRoot(path);
        var launchMods = File.Exists(ModCommands.GetMetadataPath(path)) ? ModCommands.LoadMetadata(path) : [];
        if (launchMods.Any(m => string.Equals(m.Kind, "V2", StringComparison.OrdinalIgnoreCase) && !m.IsV3))
        {
            using var modLock = await ModLock.AcquireAsync(path);
            await DeltaResolver.ResolveAndReportAsync(path);
        }
        if (launchMods.Any(m => m.IsV3) || File.Exists(TempestPathUtility.GetLocalV3ManifestPath(modsRoot)))
        {
            using var modLock = await ModLock.AcquireAsync(path);
            await V3Resolver.ResolveAndReportAsync(path, installedMods: launchMods);
        }

        var exePath = LauncherUtility.GetExecutablePath(path, platform, game);
        var defaultArgs = !noDefaultArgs;
        var is64Bit = Directory.GetParent(exePath)?.Name == "Win64";

        // Rename EasyAntiCheat folders to prevent crash when loading anti-cheat with Wine
        if (!OperatingSystem.IsWindows())
        {
            var binariesDir = Directory.GetParent(exePath)?.Parent?.FullName;
            if (binariesDir != null)
            {
                var eacPath = Path.Combine(binariesDir, "EasyAntiCheat");
                var eacPathRenamed = Path.Combine(binariesDir, "_EasyAntiCheat");
                if (Directory.Exists(eacPath) && !Directory.Exists(eacPathRenamed))
                {
                    Directory.Move(eacPath, eacPathRenamed);
                }

                var platformDir = Directory.GetParent(exePath)?.FullName;
                if (platformDir != null)
                {
                    var platformEacPath = Path.Combine(platformDir, "EasyAntiCheat");
                    var platformEacPathRenamed = Path.Combine(platformDir, "_EasyAntiCheat");
                    if (Directory.Exists(platformEacPath) && !Directory.Exists(platformEacPathRenamed))
                    {
                        Directory.Move(platformEacPath, platformEacPathRenamed);
                    }
                }
            }
        }

        var process = new Process();

        process.StartInfo.FileName = exePath;
        if (enableOpenSslFix)
        {
            process.StartInfo.Environment["OPENSSL_ia32cap"] = "~0x20000000"; // Fix for the 64bit clients not working on 10th Gen and 11th Gen Intel CPUs
        }

        foreach (var arg in args)
        {
            process.StartInfo.ArgumentList.Add(arg);
        }

        if (defaultArgs)
        {
            process.StartInfo.ArgumentList.Add("-seekfreeloadingpcconsole");
            process.StartInfo.ArgumentList.Add("-pid=402");
            process.StartInfo.ArgumentList.Add("-eac-nop-loaded");
            process.StartInfo.ArgumentList.Add("-COOKFORDEMO");
            if (gamescope)
            {
                process.StartInfo.ArgumentList.Add("-nosplash");
                process.StartInfo.ArgumentList.Add("-windowed");
            }
            homedir ??= "Tempest";
            process.StartInfo.ArgumentList.Add($"-homedir={homedir}");
        }

        // Hashed before the start so the game gets them as early as possible: it checks a
        // replaced script package as soon as it opens it.
        List<PackageHashes.Patch> hashPatches = [];
        var modsChanged = PackageHashes.ModsChangedAt(path);
        try
        {
            hashPatches = PackageHashes.ForMods(exePath, path);
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"Warning: could not compare mod files with the game's SHA-1 table: {ex.Message}");
        }

        // V3 runtime modloader: inject before the executable's entry point runs so
        // Win32 filesystem redirection is active for the very first file open.
        var modLoaderPath = ModLoader.GetDllPath(ModLoader.SidecarDirectory, is64Bit);
        var hasV3Files = !isServer && V3Resolver.HasActiveManifest(modsRoot);
        var notLoaded = ModLoader.NotLoadedReason(hasV3Files, noDlls, File.Exists(modLoaderPath));
        if (notLoaded != null) ModLoader.ReportNotLoaded(notLoaded);
        var useModLoader = hasV3Files && notLoaded == null;
        if (useModLoader)
        {
            var manifestPath = TempestPathUtility.GetLocalV3ManifestPath(modsRoot);
            process.StartInfo.Environment["TEMPEST_V3_GAME_ROOT"] = OperatingSystem.IsWindows()
                ? resolvedGameForLaunch
                : ToWinePath(resolvedGameForLaunch);
            process.StartInfo.Environment["TEMPEST_V3_MANIFEST"] = OperatingSystem.IsWindows()
                ? manifestPath
                : ToWinePath(manifestPath);
        }

        var modDlls = useModLoader
            ? ModLoader.DllsNextTo(exePath, resolvedGameForLaunch, V3Resolver.ReadManifestTargets(modsRoot))
            : [];
        if (useModLoader && OperatingSystem.IsWindows())
        {
            var envDict = new Dictionary<string, string?>();
            foreach (var (k, v) in process.StartInfo.Environment) envDict[k] = v;
            var gameArgs = process.StartInfo.ArgumentList.ToArray();
            process = await EarlyLaunch.StartWithDllAsync(exePath, gameArgs, envDict, modLoaderPath, is64Bit, hashPatches, modDlls);
        }
        else
        {
            if (useModLoader)
            {
                // Under Wine/Proton: launch through inject32/64.exe --launch <modloader.dll> -- <exe> <args...>
                var gameArgs = process.StartInfo.ArgumentList.ToArray();
                process.StartInfo.Environment["NATIVE_FILENAME"] = exePath;
                process.StartInfo.FileName = ProcessExtensions.GetInjectorPath(is64Bit);
                process.StartInfo.ArgumentList.Clear();
                process.StartInfo.ArgumentList.Add("--launch");
                process.StartInfo.ArgumentList.Add(ToWinePath(modLoaderPath));
                foreach (var (name, file) in modDlls)
                {
                    process.StartInfo.ArgumentList.Add("--import");
                    process.StartInfo.ArgumentList.Add(name);
                    process.StartInfo.ArgumentList.Add(ToWinePath(file));
                }
                process.StartInfo.ArgumentList.Add("--");
                process.StartInfo.ArgumentList.Add(ToWinePath(exePath));
                foreach (var ga in gameArgs) process.StartInfo.ArgumentList.Add(ga);
            }

            process.UseWine(isServer, !isServer && steamRuntime);
            if (gamescope) process.UseGamescope(gamescopeArgs);
            await WineExtensions.RememberOpenWindowsAsync(Path.GetFileName(exePath));
            process.Start();
            if (OperatingSystem.IsWindows())
                PackageHashes.Apply(process, hashPatches);
            else
                _ = PackageHashes.FollowUnderWineAsync(process, exePath, path, is64Bit, hashPatches, modsChanged);
        }
        if (!isServer)
        {
            diagnostics?.Start(process, path);
            GameLogs.Announce(process, args, defaultArgs ? homedir : null, diagnostics);
        }

        _ = Task.Run(async () =>
        {
            using var reader = new StreamReader(Console.OpenStandardInput());
            while (!process.HasExited)
            {
                var input = await reader.ReadLineAsync();
				
				// stdin closed (e.g. /dev/null): stop reading instead of spinning on EOF
				if (input == null) break;
                if (!input.Trim().Equals("kill", StringComparison.OrdinalIgnoreCase)) continue;

                // Kill the wrapper; the launch path stops its process tree once it exits.
                try
                {
                    process.Kill(true);
                }
                catch
                {
                    // already gone
                }
                break;
            }
        });

        // The startup fixes only pay off when they are in before the game loads its packages,
        // so they do not wait with the mod DLLs. The DLL patches nothing on a build it does not know.
        var fastStartup = Task.FromResult(false);
        if (!isServer && !noDlls && !noFastStartup && FastStartup.Supports(exePath))
        {
            var fastStartupPath = Path.Combine(ModLoader.SidecarDirectory, FastStartup.DllName);
            if (File.Exists(fastStartupPath))
                fastStartup = process.InjectLibraryAsync(fastStartupPath, is64Bit);
        }

        await Task.Delay(TimeSpan.FromSeconds(1));

        var allDlls = new List<string>();
        if (dll != null)
        {
            allDlls.AddRange(dll);
        }

        try
        {
            var resolvedGame = GameFolderResolver.Resolve(path);
            var metadataPath = ModCommands.GetMetadataPath(path);
            if (File.Exists(metadataPath))
            {
                var mods = ModCommands.LoadMetadata(path);
                foreach (var mod in mods)
                {
                    if (mod.Enabled && mod.Verified && string.Equals(mod.Kind, "V2", StringComparison.OrdinalIgnoreCase))
                    {
                        // dlls/64 and dlls/32 are per client; dlls/ itself is the legacy layout.
                        var dllsDir = Path.Combine(TempestPathUtility.GetModDirectory(resolvedGame, mod), "dlls");
                        var dlls = ModDlls.ForProcess(dllsDir, is64Bit);
                        if (dlls.Count > 0 && mod.Signer.Length == 0)
                        {
                            Console.Error.WriteLine($"[inject] skipping the DLLs of '{mod.Name}': it was installed unsigned; reinstall a signed build");
                            continue;
                        }
                        allDlls.AddRange(dlls);
                    }
                }
            }
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"Warning: Failed to load V2 mod DLLs for injection: {ex.Message}");
        }

        // `--dll` paths are taken as given, except that a DLL built for the other
        // client cannot load into this process and is skipped instead.
        var matchingDlls = allDlls.Distinct(StringComparer.OrdinalIgnoreCase).Where(d =>
        {
            var dll64 = PeImage.Is64Bit(d);
            if (dll64 is null || dll64 == is64Bit)
                return true;
            Console.Error.WriteLine($"[inject] skipping {Path.GetFileName(d)}: built for {(dll64.Value ? "Win64" : "Win32")}, the game is {(is64Bit ? "Win64" : "Win32")}");
            return false;
        }).ToList();
        if (matchingDlls.Count > 0 && noDlls)
        {
            Console.Error.WriteLine($"[inject] --no-dlls: not injecting {matchingDlls.Count} DLL(s)");
        }
        else if (matchingDlls.Count > 0)
        {
            await Task.WhenAll(matchingDlls.Select(d => process.InjectLibraryAsync(d, is64Bit)));
        }
        await fastStartup;

        return process;
    }

    private static string ToWinePath(string path)
    {
        var full = Path.GetFullPath(path);
        if (full.StartsWith('/')) return "Z:" + full.Replace('/', '\\');
        return full;
    }
}
