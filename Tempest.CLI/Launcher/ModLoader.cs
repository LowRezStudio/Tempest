namespace Tempest.CLI.Launcher;

/// <summary>
/// The Tempest V3 runtime modloader DLLs from <c>Tempest.Utils</c>: injected
/// before the game's entry point runs so Win32 filesystem hooks are active from
/// the very first file open.
/// </summary>
internal static class ModLoader
{
    public const string DllName64 = "modloader-windows_x86_64.dll";
    public const string DllName32 = "modloader-windows_x86.dll";

    public static string GetDllPath(string sidecarDirectory, bool is64Bit) =>
        Path.Combine(sidecarDirectory, is64Bit ? DllName64 : DllName32);

    /// <summary>Where the Tempest.Utils DLLs are: next to the CLI once published, in the zig output before.</summary>
    internal static readonly string SidecarDirectory =
#if DEBUG
        Path.Combine(AppContext.BaseDirectory, "../../../../Tempest.Utils/zig-out/bin");
#else
        AppContext.BaseDirectory;
#endif

    /// <summary>Whether this Tempest can load V3 mods at all: they ship together, and either client may be started.</summary>
    internal static bool IsAvailable => File.Exists(GetDllPath(SidecarDirectory, true)) && File.Exists(GetDllPath(SidecarDirectory, false));

    /// <summary>Why the V3 mods that change game files will not load in a launch, or null when they will (or there are none).</summary>
    internal static string? NotLoadedReason(bool activeManifest, bool noDlls, bool dllExists) =>
        !activeManifest ? null : noDlls ? "disabled" : dllExists ? null : "missing";

    /// <summary>
    /// The DLLs mods put next to the game's executable, name to the file in the mod store. Windows resolves the
    /// game's imports before the modloader is in, so <see cref="EarlyLaunch"/> points them there itself.
    /// </summary>
    internal static Dictionary<string, string> DllsNextTo(string exePath, string game, IReadOnlyDictionary<string, string> targets)
    {
        var folder = Path.GetRelativePath(game, Path.GetDirectoryName(exePath)!).Replace('\\', '/') + "/";
        return targets
            .Where(t => t.Key.StartsWith(folder, StringComparison.OrdinalIgnoreCase)
                && t.Key.EndsWith(".dll", StringComparison.OrdinalIgnoreCase)
                && !t.Key[folder.Length..].Contains('/'))
            .ToDictionary(t => t.Key[folder.Length..], t => t.Value, StringComparer.OrdinalIgnoreCase);
    }

    /// <summary>Tells the user the game runs unmodded. The launcher watches stderr for the marker line.</summary>
    internal static void ReportNotLoaded(string reason)
    {
        var why = reason switch
        {
            "disabled" => "mod DLLs are turned off for this launch",
            "missing" => $"Tempest's modloader DLL is missing from {Path.GetFullPath(SidecarDirectory)}; reinstall Tempest",
            _ => "Tempest's modloader DLL could not be loaded into the game",
        };
        Console.Error.WriteLine($"Warning: mods that change game files will not load: {why}.");
        Console.Error.WriteLine($"[mods-not-loaded] {reason}");
    }
}
