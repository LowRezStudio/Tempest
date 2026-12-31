using System.Diagnostics;
using System.Runtime.InteropServices;

namespace Tempest.CLI.Extensions;

/// <summary>
/// Wine runtime mode used by the most recent game launch.
/// Helper processes (tasklist, injector, ...) must use the same wine as the game
/// so they join the same wineserver, so UseWine() records the mode it chose and
/// UseWineBinary() follows it.
/// </summary>
internal enum WineRuntimeMode
{
    Auto,
    SystemWine,
    Proton,
}

internal static class WineExtensions
{
    /// <summary>Runtime chosen for the last game process (set by UseWine).</summary>
    private static WineRuntimeMode _gameRuntime = WineRuntimeMode.Auto;

    public static Process UseWine(this Process process, bool forceSystemWine = false, bool useSteamRuntime = true)
    {
        // You obviously don't need wine on Windows
        if (RuntimeInformation.IsOSPlatform(OSPlatform.Windows)) return process;

        process.StartInfo.EnvironmentVariables[LaunchMarkerVariable] = LaunchMarker;

        var protonDir = forceSystemWine ? null : ResolveProtonDirectory();

        // A server launch should stick to plain Wine (Proton is overkill for it) unless
        // no system Wine is available at all.
        if (forceSystemWine && !IsSystemWineAvailable())
        {
            Console.Error.WriteLine("Warning: system Wine was not found; falling back to Proton for this launch.");
            protonDir = ResolveProtonDirectory();
        }

        if (protonDir != null)
        {
            _gameRuntime = WineRuntimeMode.Proton;
            return UseProton(process, protonDir, useSteamRuntime);
        }

        _gameRuntime = WineRuntimeMode.SystemWine;
        return UseSystemWine(process);
    }

    /// <summary>
    /// Applies the runtime chosen for the current game to a *helper* process
    /// (cmd.exe, tasklist.exe, wmic.exe, inject32/64.exe). In Proton mode helpers run
    /// through Proton's own wine binary so they share the game's wineserver.
    /// </summary>
    public static Process UseWineBinary(this Process process)
    {
        if (RuntimeInformation.IsOSPlatform(OSPlatform.Windows)) return process;

        if (ResolveRuntime() == WineRuntimeMode.Proton && ResolveProtonDirectory() is { } protonDir)
        {
            return UseProtonWine(process, protonDir);
        }

        return UseSystemWine(process);
    }

    private static Process UseSystemWine(Process process)
    {
        var prefix = GetPrefix();
        var filename = process.StartInfo.FileName;

        if (!Directory.Exists(prefix))
        {
            Directory.CreateDirectory(prefix);
        }

        process.StartInfo.EnvironmentVariables["WINEPREFIX"] = prefix;

        SetCommonWineEnvironment(process);

        process.StartInfo.FileName = Environment.GetEnvironmentVariable("WINE") ?? "wine";

        InsertExecutableFirst(process, filename);

        return process;
    }

    private static Process UseProton(Process process, string protonDir, bool useSteamRuntime)
    {
        var dataPath = EnsureProtonCompatDataPath(GetPrefix());
        var filename = process.StartInfo.FileName;

        if (!Directory.Exists(dataPath))
        {
            Directory.CreateDirectory(dataPath);
        }

        process.StartInfo.EnvironmentVariables["STEAM_COMPAT_DATA_PATH"] = dataPath;
        // Same prefix for helper processes so they connect to the game's wineserver.
        process.StartInfo.EnvironmentVariables["WINEPREFIX"] = Path.Combine(dataPath, "pfx");

        if (GetSteamRoot() is { } steamRoot)
        {
            process.StartInfo.EnvironmentVariables["STEAM_COMPAT_CLIENT_INSTALL_PATH"] = steamRoot;
        }

        // Always report the game as "playing" to the Steam client (rich presence) by registering
        // the Steam AppId through Proton's lsteamclient bridge. Needs Steam running to take effect.
        if (IsSteamRunning())
        {
            var appId = TempestPathUtility.SteamAppId.ToString();
            process.StartInfo.EnvironmentVariables["SteamAppId"] = appId;
            process.StartInfo.EnvironmentVariables["SteamGameId"] = appId;
            process.StartInfo.EnvironmentVariables["SteamOverlayGameId"] = appId;
            Console.Error.WriteLine($"Reporting game to Steam as AppId {appId}");
        }
        else
        {
            Console.Error.WriteLine("Steam isn't running, so the game won't be shown as playing on Steam.");
        }

        SetCommonWineEnvironment(process);

        // waitforexitandrun first waits for the prefix's wineserver to exit, so with another window
        // of the game open (or starting) it would wait for that one to close.
        var exeForPrefix = process.StartInfo.EnvironmentVariables.ContainsKey("NATIVE_FILENAME") && !string.IsNullOrEmpty(process.StartInfo.EnvironmentVariables["NATIVE_FILENAME"])
            ? Path.GetFileName(process.StartInfo.EnvironmentVariables["NATIVE_FILENAME"]!)
            : Path.GetFileName(filename);
        var verb = ClearIdleProtonPrefix(dataPath, exeForPrefix) ? "run" : "waitforexitandrun";

        var originalArgs = process.StartInfo.ArgumentList.ToArray();
        process.StartInfo.ArgumentList.Clear();

        // Optionally run Proton inside Steam's Linux Runtime (pressure-vessel).
        var command = Path.Combine(protonDir, "proton");
        if (useSteamRuntime && OperatingSystem.IsLinux() && ResolveSteamLinuxRuntime() is { } slrRun)
        {
            if (IsSteamRuntimeCompatible(slrRun))
            {
                process.StartInfo.FileName = slrRun;
                process.StartInfo.ArgumentList.Add("--");
                process.StartInfo.ArgumentList.Add(command);
            }
            else
            {
                Console.Error.WriteLine(
                    "Warning: Steam Linux Runtime is not compatible with the selected Proton build (needs Python 3.11+), " +
                    "launching Proton directly instead.");
                process.StartInfo.FileName = command;
            }
        }
        else
        {
            process.StartInfo.FileName = command;
        }

        process.StartInfo.ArgumentList.Add(verb);
        process.StartInfo.ArgumentList.Add(filename);
        foreach (var arg in originalArgs) process.StartInfo.ArgumentList.Add(arg);

        return process;
    }

    private static Process UseProtonWine(Process process, string protonDir)
    {
        var dataPath = EnsureProtonCompatDataPath(GetPrefix());
        var winePrefix = Path.Combine(dataPath, "pfx");
        var filename = process.StartInfo.FileName;

        if (!Directory.Exists(winePrefix))
        {
            Directory.CreateDirectory(winePrefix);
        }

        process.StartInfo.EnvironmentVariables["WINEPREFIX"] = winePrefix;

        SetCommonWineEnvironment(process);
        MatchWineserverSync(process, dataPath);

        var wineBinary = GetProtonWineBinary(protonDir);
        if (wineBinary == null)
        {
            throw new Exception($"Couldn't find a wine binary in Proton directory '{protonDir}' (looked for files/bin/wine64 and files/bin/wine)");
        }

        process.StartInfo.FileName = wineBinary;

        // Proton's wine needs its bundled libraries.
        var libDirs = new[]
        {
            Path.Combine(protonDir, "files", "lib", "x86_64-linux-gnu"),
            Path.Combine(protonDir, "files", "lib", "i386-linux-gnu"),
        };
        var hasLdPath = process.StartInfo.EnvironmentVariables.ContainsKey("LD_LIBRARY_PATH");
        var existingLdPath = hasLdPath ? process.StartInfo.EnvironmentVariables["LD_LIBRARY_PATH"] : null;
        var extra = string.Join(':', libDirs.Where(Directory.Exists));
        process.StartInfo.EnvironmentVariables["LD_LIBRARY_PATH"] = !hasLdPath || string.IsNullOrEmpty(existingLdPath)
            ? extra
            : $"{extra}:{existingLdPath}";

        InsertExecutableFirst(process, filename);

        return process;
    }

    /// <summary>
    /// Proton's script picks the sync mode the game's wineserver starts with. A Wine process set to
    /// another one exits at once, and with WINEDEBUG=-all doesn't say why.
    /// </summary>
    private static void MatchWineserverSync(Process process, string dataPath)
    {
        var server = ProtonPrefixProcesses(dataPath, "wineserver").FirstOrDefault(p => p.IsExe).Environment;
        if (server == null) return;
        foreach (var name in new[] { "WINENTSYNC", "WINEFSYNC", "WINEESYNC" })
            process.StartInfo.Environment[name] = GetVariable(server, name);
    }

    public static Process UseGamescope(this Process process, string? gamescopeArgs = "-f --force-grab-cursor")
    {
        // Gamescope is a Linux-only compositor
        if (!OperatingSystem.IsLinux()) return process;

        var filename = process.StartInfo.FileName;
        var extraArgs = string.IsNullOrWhiteSpace(gamescopeArgs)
            ? []
            : gamescopeArgs.Split(' ', StringSplitOptions.RemoveEmptyEntries);

        if (process.StartInfo.ArgumentList.Count > 0)
        {
            var originalArgs = process.StartInfo.ArgumentList.ToArray();
            process.StartInfo.ArgumentList.Clear();
            foreach (var arg in extraArgs) process.StartInfo.ArgumentList.Add(arg);
            process.StartInfo.ArgumentList.Add("--");
            process.StartInfo.ArgumentList.Add(filename);
            foreach (var arg in originalArgs) process.StartInfo.ArgumentList.Add(arg);
            process.StartInfo.FileName = "gamescope";
        }
        else
        {
            var prefix = extraArgs.Length > 0 ? string.Join(" ", extraArgs) + " " : "";
            process.StartInfo.Arguments = $"{prefix}-- {filename} {process.StartInfo.Arguments}";
            process.StartInfo.FileName = "gamescope";
        }

        return process;
    }

    public static async Task KillProcessTree(Process process, bool sweepPrefix = true)
    {
        var markers = new List<string>();
        // Read only for the sweep: EarlyLaunch looks the game up by id, and such a process has no StartInfo.
        if (sweepPrefix && OperatingSystem.IsLinux())
        {
            if (process.StartInfo.EnvironmentVariables.ContainsKey("STEAM_COMPAT_DATA_PATH") &&
                process.StartInfo.EnvironmentVariables["STEAM_COMPAT_DATA_PATH"] is { } compat && !string.IsNullOrEmpty(compat))
                markers.Add(compat);
            if (process.StartInfo.EnvironmentVariables.ContainsKey("WINEPREFIX") &&
                process.StartInfo.EnvironmentVariables["WINEPREFIX"] is { } wpref && !string.IsNullOrEmpty(wpref))
                markers.Add(wpref);
        }

        if (markers.Count > 0)
        {
            foreach (var procDir in Directory.EnumerateDirectories("/proc"))
            {
                var pidText = Path.GetFileName(procDir);
                if (!int.TryParse(pidText, out var pid) || pid <= 0 || pid == process.Id) continue;

                try
                {
                    var env = File.ReadAllText(Path.Combine(procDir, "environ"));
                    if (markers.Any(env.Contains))
                    {
                        Process.GetProcessById(pid).Kill(true);
                    }
                }
                catch
                {
                    // process already gone or not ours to read
                }
            }
        }

        try
        {
            process.Kill(true);
        }
        catch
        {
            // already gone
        }

        try
        {
            await process.WaitForExitAsync();
        }
        catch
        {
            // ignore
        }
    }

    /// <summary>
    /// Once the game is gone from a Proton launch's prefix, stops what the session left there.
    /// </summary>
    public static void ClearIdleProtonPrefix(Process process)
    {
        var env = process.StartInfo.EnvironmentVariables;
        if (!env.ContainsKey("STEAM_COMPAT_DATA_PATH") || env["STEAM_COMPAT_DATA_PATH"] is not { Length: > 0 } dataPath) return;
        if (!env.ContainsKey("NATIVE_FILENAME") || env["NATIVE_FILENAME"] is not { Length: > 0 } nativeFilename) return;
        ClearIdleProtonPrefix(dataPath, Path.GetFileName(nativeFilename));
    }

    /// <summary>
    /// Every process a launch starts under Wine carries this, naming the CLI that launched it.
    /// </summary>
    private const string LaunchMarkerVariable = "TEMPEST_LAUNCH";

    // The start time tells this CLI apart from a later process that got its pid.
    private static readonly string LaunchMarker =
        $"{Environment.ProcessId}:{Process.GetCurrentProcess().StartTime.Ticks}";

    private static bool IsOtherLaunchAlive(string? marker)
    {
        if (marker == null || marker == LaunchMarker) return false;
        var parts = marker.Split(':');
        if (parts.Length != 2 || !int.TryParse(parts[0], out var pid) || !long.TryParse(parts[1], out var ticks)) return false;
        try
        {
            return Process.GetProcessById(pid).StartTime.Ticks == ticks;
        }
        catch
        {
            return false;
        }
    }

    /// <summary>
    /// Stops what is left in a Proton prefix when no launch uses it anymore: a wineserver that a stuck
    /// process keeps up, a Proton still waiting on it. waitforexitandrun waits for all of that before
    /// it starts the game, so left alone it holds back every launch until a reboot.
    /// </summary>
    /// <returns>Whether a window of the game, or another launch on its way, still uses the prefix.</returns>
    private static bool ClearIdleProtonPrefix(string dataPath, string exeName)
    {
        var processes = ProtonPrefixProcesses(dataPath, exeName);
        if (processes.Any(p => p.IsExe || IsOtherLaunchAlive(GetVariable(p.Environment, LaunchMarkerVariable)))) return true;
        if (processes.Count == 0) return false;

        Console.Error.WriteLine($"Stopping {processes.Count} process(es) left in the Proton prefix");
        var killed = new List<Process>();
        foreach (var (pid, _, _) in processes)
        {
            try
            {
                var leftover = Process.GetProcessById(pid);
                leftover.Kill();
                killed.Add(leftover);
            }
            catch
            {
                // already gone
            }
        }
        foreach (var leftover in killed)
        {
            try
            {
                leftover.WaitForExit(TimeSpan.FromSeconds(2));
            }
            catch
            {
                // already gone
            }
        }
        return false;
    }

    /// <summary>
    /// The processes of a Proton prefix, found by the STEAM_COMPAT_DATA_PATH or WINEPREFIX they inherit
    /// rather than by asking Wine, so a wedged wineserver can't hide them.
    /// </summary>
    /// <param name="dataPath">The prefix's STEAM_COMPAT_DATA_PATH.</param>
    /// <param name="exeName">The exe to tell apart, e.g. Paladins.exe.</param>
    /// <returns>Each process, whether it runs <paramref name="exeName"/>, and its environment.</returns>
    private static List<(int Pid, bool IsExe, string[] Environment)> ProtonPrefixProcesses(string dataPath, string exeName)
    {
        var found = new List<(int, bool, string[])>();
        if (!OperatingSystem.IsLinux()) return found;

        string[] markers = [$"STEAM_COMPAT_DATA_PATH={dataPath}", $"WINEPREFIX={Path.Combine(dataPath, "pfx")}"];
        foreach (var procDir in Directory.EnumerateDirectories("/proc"))
        {
            if (!int.TryParse(Path.GetFileName(procDir), out var pid) || pid == Environment.ProcessId) continue;
            try
            {
                var env = File.ReadAllText(Path.Combine(procDir, "environ")).Split('\0');
                if (!env.Any(markers.Contains)) continue;
                found.Add((pid, IsWindowsProcess(procDir, exeName), env));
            }
            catch
            {
                // process already gone or not ours to read
            }
        }
        return found;
    }

    private static string? GetVariable(string[] environment, string name) =>
        environment.FirstOrDefault(e => e.StartsWith($"{name}=", StringComparison.Ordinal))?[(name.Length + 1)..];

    /// <summary>
    /// Whether a /proc entry is a Windows process of this exe. Wine names a process after its exe and
    /// shows the exe's path as its first argument. Only that counts: Proton's own command line has the
    /// exe as a later argument.
    /// </summary>
    private static bool IsWindowsProcess(string procDir, string exeName)
    {
        var comm = File.ReadAllText(Path.Combine(procDir, "comm")).Trim();
        var argv0 = File.ReadAllText(Path.Combine(procDir, "cmdline")).Split('\0')[0];
        return comm.Equals(exeName, StringComparison.OrdinalIgnoreCase) ||
               argv0.Split('/', '\\')[^1].Equals(exeName, StringComparison.OrdinalIgnoreCase);
    }

    /// <summary>
    /// Whether this launch's process of this exe may run, answered without starting a Wine: a helper
    /// run before Proton has the prefix up holds back the launch. Always true without a /proc.
    /// </summary>
    public static bool IsStarted(string exeName) =>
        !OperatingSystem.IsLinux() || WindowsProcesses(exeName).Any(IsOfThisLaunch);

    /// <summary>The /proc entries of the processes of this exe, under any Wine.</summary>
    private static IEnumerable<string> WindowsProcesses(string exeName) =>
        Directory.EnumerateDirectories("/proc").Where(procDir =>
        {
            if (!int.TryParse(Path.GetFileName(procDir), out _)) return false;
            try
            {
                return IsWindowsProcess(procDir, exeName);
            }
            catch
            {
                // process already gone or not ours to read
                return false;
            }
        });

    private static bool IsOfThisLaunch(string procDir)
    {
        try
        {
            return GetVariable(File.ReadAllText(Path.Combine(procDir, "environ")).Split('\0'), LaunchMarkerVariable) == LaunchMarker;
        }
        catch (UnauthorizedAccessException)
        {
            // The kernel hides the environment of a Wine that was given capabilities.
            return true;
        }
        catch (IOException)
        {
            return false;
        }
    }

    /// <summary>Wine PIDs of the windows of the game that were open before this launch.</summary>
    private static HashSet<int> _otherWindows = [];

    /// <summary>Wine PID of this launch's game, once found.</summary>
    private static int _gamePid;

    /// <summary>
    /// To be called right before the game is started: tasklist can't tell its windows apart, and Wine
    /// reuses PIDs, so a new window's need not be the highest.
    /// </summary>
    public static async Task RememberOpenWindowsAsync(string exeName)
    {
        if (OperatingSystem.IsLinux() && WindowsProcesses(exeName).Any())
            _otherWindows = await GetProcessIds(exeName);
    }

    public static async Task<int> GetProcessId(this Process process)
    {
        // You obviously don't need any of this for native platforms
        if (RuntimeInformation.IsOSPlatform(OSPlatform.Windows)) return process.Id;

        var filename = Path.GetFileName(process.StartInfo.EnvironmentVariables["NATIVE_FILENAME"]) ?? throw new Exception("'NATIVE_FILENAME' Environment Variable is somehow null, this isn't your fault.");
        return await GetProcessId(filename);
    }

    public static string GetPrefix()
    {
        var envPrefix = Environment.GetEnvironmentVariable("WINEPREFIX");
        if (!string.IsNullOrEmpty(envPrefix))
        {
            return Path.GetFullPath(envPrefix);
        }

        if (OperatingSystem.IsLinux() && ResolveRuntime() == WineRuntimeMode.Proton)
        {
            return Path.GetFullPath(TempestPathUtility.GetProtonDataDirectory());
        }

        return Path.GetFullPath(TempestPathUtility.GetWinePrefixDirectory());
    }

    public static Task WaitForPrefix()
    {
        var process = new Process();

        process.StartInfo.FileName = "cmd.exe";
        process.StartInfo.Arguments = "/c echo DONE";

        process.UseWineBinary().Start();

        return process.WaitForExitAsync();
    }

    /// <summary>
    /// Runs a Windows helper in the game's prefix.
    /// </summary>
    /// <returns>Its output, or null when it failed or didn't answer in time: a wedged wineserver would
    /// otherwise hang the launch along with it.</returns>
    private static async Task<string?> RunWineHelper(string fileName, string arguments)
    {
        var process = new Process();

        process.StartInfo.FileName = fileName;
        process.StartInfo.Arguments = arguments;
        process.StartInfo.RedirectStandardOutput = true;
        process.StartInfo.CreateNoWindow = true;

        process.UseWineBinary().Start();

        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(20));
        try
        {
            var output = await process.StandardOutput.ReadToEndAsync(timeout.Token);
            await process.WaitForExitAsync(timeout.Token);
            return process.ExitCode == 0 ? output : null;
        }
        catch (OperationCanceledException)
        {
            Console.Error.WriteLine($"Warning: {fileName} didn't answer within 20 seconds");
            try
            {
                process.Kill(true);
            }
            catch
            {
                // already gone
            }
            return null;
        }
    }

    /// <returns>The Wine PID of this launch's game, or 0 while it isn't up.</returns>
    public static async Task<int> GetProcessId(string processName)
    {
        if (_gamePid != 0) return _gamePid;
        // Any earlier, tasklist would start a wineserver without the sync mode Proton gives the game's.
        if (!IsStarted(processName)) return 0;
        // Should another launch have started its window meanwhile, the highest is almost always the newest.
        return _gamePid = (await GetProcessIds(processName)).Except(_otherWindows).DefaultIfEmpty().Max();
    }

    private static async Task<HashSet<int>> GetProcessIds(string processName)
    {
        var pids = new HashSet<int>();
        var output = await RunWineHelper("tasklist.exe", "/fo csv");
        if (output == null) return pids;

        foreach (var line in output.Split('\n'))
        {
            if (line.Contains($"\"{processName}\"", StringComparison.OrdinalIgnoreCase))
            {
                // Split by quotes and get the PID (should be the next quoted value after process name)
                var parts = line.Split('"');
                for (int i = 0; i < parts.Length - 1; i++)
                {
                    if (parts[i].Equals(processName, StringComparison.OrdinalIgnoreCase) && i + 2 < parts.Length)
                    {
                        if (int.TryParse(parts[i + 2], out int pid))
                        {
                            pids.Add(pid);
                            break;
                        }
                    }
                }
            }
        }

        return pids;
    }

    public static async Task<bool> IsWinePidAlive(int pid)
    {
        var output = await RunWineHelper("tasklist.exe", $"/FI \"PID eq {pid}\" /fo csv");
        // No answer isn't an answer: the game is only taken for gone when Wine says so.
        return output?.Contains($"\"{pid}\"") ?? true;
    }

    public static Task KillWinePid(int pid) => RunWineHelper("taskkill.exe", $"/F /T /PID {pid}");

    private static string? ResolveProtonDirectory()
    {
        var env = Environment.GetEnvironmentVariable("PROTON");
        if (!string.IsNullOrWhiteSpace(env))
        {
            if (env.Equals("wine", StringComparison.OrdinalIgnoreCase) ||
                env.Equals("false", StringComparison.OrdinalIgnoreCase) ||
                env.Equals("off", StringComparison.OrdinalIgnoreCase) ||
                env.Equals("system", StringComparison.OrdinalIgnoreCase))
            {
                return null;
            }

            var dir = ExpandTilde(env);
            if (IsProtonDirectory(dir))
            {
                return dir;
            }

            Console.Error.WriteLine($"Warning: PROTON environment variable points to '{env}', which doesn't look like a Proton installation. Falling back to system Wine.");
            return null;
        }

        return DetectProtonDirectoryCached();
    }

    private static string? _detectedProtonDir;
    private static bool _detectedProton;
    private static bool _protonAnnounced;

    private static string? DetectProtonDirectoryCached()
    {
        if (!_detectedProton)
        {
            _detectedProton = true;
            _detectedProtonDir = DetectProtonDirectory();
            if (_detectedProtonDir != null && !_protonAnnounced)
            {
                _protonAnnounced = true;
                Console.Error.WriteLine($"Using Proton: {_detectedProtonDir} (set PROTON to a directory to override, or PROTON=wine to force system Wine)");
            }
        }
        return _detectedProtonDir;
    }

    /// <summary>
    /// The runtime in effect: the one chosen for the running game if any,
    /// otherwise the configured/auto-detected one.
    /// </summary>
    private static WineRuntimeMode ResolveRuntime()
    {
        if (_gameRuntime != WineRuntimeMode.Auto) return _gameRuntime;
        return ResolveProtonDirectory() != null ? WineRuntimeMode.Proton : WineRuntimeMode.SystemWine;
    }

    /// <summary>Auto-detects Proton installations, best first (used by the launcher UI and the Auto fallback).</summary>
    public static IEnumerable<string> EnumerateProtonDirectories()
    {
        if (!OperatingSystem.IsLinux()) yield break;

        var candidates = new List<string>();
        var seenRoots = new HashSet<string>(StringComparer.Ordinal);

        // Steam (and Flatpak Steam) installs. Roots such as ~/.steam/root are often symlinks to
        // the same install; resolve and dedupe them so each Proton shows up exactly once.
        foreach (var root in SteamInstallRoots())
        {
            var real = ResolveRoot(root);
            if (!seenRoots.Add(real)) continue;

            var compatTools = Path.Combine(real, "compatibilitytools.d");
            if (Directory.Exists(compatTools))
            {
                foreach (var dir in Directory.GetDirectories(compatTools))
                {
                    if (IsProtonDirectory(dir)) candidates.Add(dir);
                }
            }

            // Valve's built-in Proton installs live under steamapps/common, not compatibilitytools.d.
            var common = Path.Combine(real, "steamapps", "common");
            if (Directory.Exists(common))
            {
                foreach (var dir in Directory.GetDirectories(common))
                {
                    if (dir.Contains("Proton", StringComparison.OrdinalIgnoreCase) && IsProtonDirectory(dir))
                    {
                        candidates.Add(dir);
                    }
                }
            }
        }

        // System-wide installs (rare).
        foreach (var root in new[] { "/usr/share/steam", "/usr/local/share/steam" })
        {
            var compatTools = Path.Combine(root, "compatibilitytools.d");
            if (!Directory.Exists(compatTools)) continue;
            foreach (var dir in Directory.GetDirectories(compatTools))
            {
                if (IsProtonDirectory(dir)) candidates.Add(dir);
            }
        }

        foreach (var candidate in candidates.OrderByDescending(GetProtonVersionKey))
        {
            yield return candidate;
        }
    }

    private static IEnumerable<string> SteamInstallRoots()
    {
        foreach (var root in new[]
        {
            "~/.steam/root",
            "~/.steam/steam",
            "~/.local/share/Steam",
            "~/.var/app/com.valvesoftware.Steam/data/Steam",
        })
        {
            var full = ExpandTilde(root);
            if (Directory.Exists(full)) yield return full;
        }
    }

    /// <summary>Resolves a final-component symlink (e.g. ~/.steam/root) using the managed API.</summary>
    private static string ResolveRoot(string path)
    {
        try
        {
            return new DirectoryInfo(path).ResolveLinkTarget(true)?.FullName ?? Path.GetFullPath(path);
        }
        catch
        {
            return Path.GetFullPath(path);
        }
    }

    private static string? DetectProtonDirectory() => EnumerateProtonDirectories().FirstOrDefault();

    private static string GetProtonVersionKey(string dir)
    {
        var versionFile = Path.Combine(dir, "version");
        return File.Exists(versionFile) ? File.ReadAllText(versionFile).Trim() : dir;
    }

    private static bool IsProtonDirectory(string dir)
    {
        if (!Directory.Exists(dir)) return false;
        var proton = Path.Combine(dir, "proton");
        return File.Exists(proton);
    }

    private static string? GetProtonWineBinary(string protonDir)
    {
        foreach (var relative in new[] { "files/bin/wine64", "files/bin/wine" })
        {
            var candidate = Path.Combine(protonDir, relative);
            if (File.Exists(candidate)) return candidate;
        }
        return null;
    }

    /// <summary>True when the Steam client is running (its IPC socket dir exists).
    /// Needed for Steam AppId registration / rich presence.</summary>
    private static bool IsSteamRunning()
    {
        try
        {
            return Directory.GetDirectories("/tmp")
                .Any(d => d.Contains(".com.valvesoftware.Steam", StringComparison.OrdinalIgnoreCase));
        }
        catch
        {
            return false;
        }
    }

    /// <summary>
    /// Proton's protonfixes extracts a game id from digits in STEAM_COMPAT_DATA_PATH; without any
    /// digits the script crashes. Ensure the path always ends with the game's Steam AppId.
    /// </summary>
    private static string EnsureProtonCompatDataPath(string dataPath)
    {
        if (dataPath.Any(char.IsDigit)) return dataPath;
        return Path.Combine(dataPath, TempestPathUtility.SteamAppId.ToString());
    }

    private static bool IsSystemWineAvailable()
    {
        if (!string.IsNullOrWhiteSpace(Environment.GetEnvironmentVariable("WINE"))) return true;
        return FindOnPath("wine") != null;
    }

    private static string? FindOnPath(string name)
    {
        var path = Environment.GetEnvironmentVariable("PATH");
        if (string.IsNullOrEmpty(path)) return null;
        foreach (var dir in path.Split(Path.PathSeparator, StringSplitOptions.RemoveEmptyEntries))
        {
            var candidate = Path.Combine(dir, name);
            if (File.Exists(candidate)) return candidate;
        }
        return null;
    }

    /// <summary>Returns the Steam install root if one exists (used for STEAM_COMPAT_CLIENT_INSTALL_PATH and SLR lookups).</summary>
    private static string? GetSteamRoot()
    {
        if (!OperatingSystem.IsLinux()) return null;

        return SteamInstallRoots()
            .FirstOrDefault(r => File.Exists(Path.Combine(r, "steamapps", "libraryfolders.vdf")));
    }

    /// <summary>Finds Steam Linux Runtime "sniper" across all Steam library folders (from libraryfolders.vdf).</summary>
    private static string? ResolveSteamLinuxRuntime()
    {
        if (!OperatingSystem.IsLinux()) return null;

        var roots = new List<string>();
        if (GetSteamRoot() is { } steamRoot)
        {
            roots.Add(steamRoot);
            roots.AddRange(ReadLibraryFolders(Path.Combine(steamRoot, "steamapps", "libraryfolders.vdf")));
        }
        // Flatpak Steam keeps its library file elsewhere
        var flatpak = ExpandTilde("~/.var/app/com.valvesoftware.Steam/data/Steam");
        if (Directory.Exists(flatpak) && !roots.Contains(flatpak))
        {
            roots.Add(flatpak);
            roots.AddRange(ReadLibraryFolders(Path.Combine(flatpak, "steamapps", "libraryfolders.vdf")));
        }

        foreach (var root in roots)
        {
            var run = Path.Combine(root, "steamapps", "common", "SteamLinuxRuntime_sniper", "run");
            if (File.Exists(run) && IsExecutable(run))
            {
                return run;
            }
        }

        return null;
    }

    /// <summary>Parses steamapps/libraryfolders.vdf without regex (AOT-safe): collects library paths.</summary>
    private static IEnumerable<string> ReadLibraryFolders(string vdfPath)
    {
        if (!File.Exists(vdfPath)) yield break;
        foreach (var line in File.ReadAllLines(vdfPath))
        {
            var trimmed = line.Trim();
            if (!trimmed.StartsWith("\"path\"")) continue;
            var first = trimmed.IndexOf('"', 7);
            var last = trimmed.LastIndexOf('"');
            if (first < 0 || last <= first) continue;
            var path = trimmed.Substring(first + 1, last - first - 1);
            if (path.Length > 0) yield return path;
        }
    }

    /// <summary>
    /// Steam Linux Runtime must be new enough to run the (modern) Proton script: it requires
    /// Python 3.11+ (typing.Self). Probe the runtime's own python directly and cache the result.
    /// </summary>
    private static string? _steamRuntimeCompatKey;
    private static bool _steamRuntimeCompatible;

    private static bool IsSteamRuntimeCompatible(string slrRun)
    {
        var dir = Path.GetDirectoryName(slrRun);
        if (dir == null) return false;

        if (_steamRuntimeCompatKey == dir) return _steamRuntimeCompatible;

        _steamRuntimeCompatKey = dir;
        _steamRuntimeCompatible = false;

        try
        {
            // The runtime's own python binary (host-arch) can be executed directly, no container spawn needed.
            var python = Directory.GetDirectories(Path.Combine(dir, "var"))
                .Select(tmp => Path.Combine(tmp, "usr", "bin", "python3"))
                .FirstOrDefault(File.Exists);

            if (python == null) return false;

            var psi = new ProcessStartInfo
            {
                FileName = python,
                Arguments = "--version",
                RedirectStandardOutput = true,
                RedirectStandardError = true,
                UseShellExecute = false,
                CreateNoWindow = true,
            };
            using var proc = Process.Start(psi);
            var output = proc!.StandardError.ReadToEnd() + proc.StandardOutput.ReadToEnd();
            proc.WaitForExit(5000);
            if (proc.HasExited && proc.ExitCode != 0) return false;

            // output like "Python 3.9.2" or "Python 3.11.8"
            var match = System.Text.RegularExpressions.Regex.Match(output, @"Python (\d+)\.(\d+)");
            if (match.Success)
            {
                int.TryParse(match.Groups[1].Value, out var major);
                int.TryParse(match.Groups[2].Value, out var minor);
                var compatible = major > 3 || (major == 3 && minor >= 11);
                _steamRuntimeCompatible = compatible;
                return compatible;
            }
        }
        catch
        {
            // ignore
        }

        return false;
    }

    private static bool IsExecutable(string path)
    {
        if (!OperatingSystem.IsLinux()) return false;
        try
        {
            var mode = File.GetUnixFileMode(path);
            return (mode & UnixFileMode.UserExecute) != 0;
        }
        catch
        {
            return false;
        }
    }

    private static string ExpandTilde(string path)
    {
        if (path == "~") return Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        return path.StartsWith("~/", StringComparison.Ordinal)
            ? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), path[2..])
            : path;
    }

    private static void SetCommonWineEnvironment(Process process)
    {
        // disable all kinds of logs
        process.StartInfo.EnvironmentVariables["DXVK_LOG_LEVEL"] = "none";
        process.StartInfo.EnvironmentVariables["DXVK_LOG_PATH"] = "/dev/null";
        process.StartInfo.EnvironmentVariables["WINEDEBUG"] = "-all";
        if (!process.StartInfo.EnvironmentVariables.ContainsKey("NATIVE_FILENAME") || string.IsNullOrEmpty(process.StartInfo.EnvironmentVariables["NATIVE_FILENAME"]))
            process.StartInfo.EnvironmentVariables["NATIVE_FILENAME"] = process.StartInfo.FileName;
    }

    private static void InsertExecutableFirst(Process process, string filename)
    {
        if (process.StartInfo.ArgumentList.Count > 0)
        {
            process.StartInfo.ArgumentList.Insert(0, filename);
        }
        else
        {
            process.StartInfo.Arguments = $"\"{filename.Replace("\"", "\\\"")}\" {process.StartInfo.Arguments}";
        }
    }
}