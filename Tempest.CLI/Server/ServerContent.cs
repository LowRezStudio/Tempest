namespace Tempest.CLI.Server;

/// <summary>
/// Which files of an installed game folder a dedicated-server folder has.
/// Shared by <c>tempest server strip</c> and <c>tempest rigby restore --server</c>.
/// </summary>
internal enum BinaryArchitecture
{
    Win32,
    Win64,
}

internal static class ServerContent
{
    /// <summary>Files shared by both Win64 and Win32 server installs.</summary>
    private static readonly HashSet<string> CommonBinaryFiles = new(StringComparer.OrdinalIgnoreCase)
    {
        "paladins.exe",
        "steam_appid.txt",
        "dbghelp.dll",
        "atc_api.dll",
        "MctsInterface.dll",
        "fannfloat.dll",
        "libowgameevents.dll",
        "tbbmalloc.dll",
        "substance_linker.dll",
        "substance_sse2_blend.dll",
    };

    /// <summary>64-bit-only imports and dynamically loaded engine modules.</summary>
    private static readonly HashSet<string> Win64OnlyFiles = new(StringComparer.OrdinalIgnoreCase)
    {
        "CoherentUI64.dll",
        "CoherentUI64_Native.dll",
        "discord_game_sdk.dll",
        "EOSSDK-Win64-Shipping.dll",
        "libvorbisfile_64.dll",
        "libvorbis_64.dll",
        "libogg_64.dll",
        "nvtt_64.dll",
        "steam_api64.dll",
        "vivoxsdk_x64.dll",
        "ortp_x64.dll",
        "PhysXLoader64.dll",
        "PhysXCore64.dll",
        "PhysXExtensions64.dll",
        "PhysXDevice64.dll",
        "PhysX3GpuCHECKED_x64.dll",
        "PhysXCooking64.dll",
        "NxCharacter64.dll",
        "cudart64_30_9.dll",
        "ApexFrameworkCHECKED_x64.dll",
        "APEX_DestructibleCHECKED_x64.dll",
        "APEX_ClothingCHECKED_x64.dll",
        "APEX_ClothingGPUCHECKED_x64.dll",
        "libresample_x64.dll",
        "libzstd.dll",
        "zlib.dll",
        "solstice.dll",
    };

    /// <summary>32-bit-only imports and dynamically loaded engine modules (up to 0.57).</summary>
    private static readonly HashSet<string> Win32OnlyFiles = new(StringComparer.OrdinalIgnoreCase)
    {
        "CoherentUI.dll",
        "CoherentUI_Native.dll",
        "libvorbisfile.dll",
        "libvorbis.dll",
        "libogg.dll",
        "nvtt.dll",
        "steam_api.dll",
        "vivoxsdk.dll",
        "ortp.dll",
        "PhysXLoader.dll",
        "PhysXCore.dll",
        "PhysXExtensions.dll",
        "PhysXDevice.dll",
        "PhysX3GpuCHECKED_x86.dll",
        "PhysXCooking.dll",
        "NxCharacter.dll",
        "cudart32_41_22.dll",
        "ApexFrameworkCHECKED_x86.dll",
        "APEX_DestructibleCHECKED_x86.dll",
        "APEX_ClothingCHECKED_x86.dll",
        "APEX_ClothingGPUCHECKED_x86.dll",
        "libresample.dll",
    };

    private static readonly string[] Roots = ["binaries", "chaosgame", "engine"];
    private static readonly string[] CookedPrefixes = ["chaosgame/cookedpcconsole/", "chaosgame/cookedpcserver/"];
    private static readonly string[] ClientOnlyPieces =
        ["ui", "lobby", "trans", "spectator", "spray", "emote", "announcer", "vox", "vgs", "deathstamp"];

    /// <summary>The game's own packages that run such a word into another one.</summary>
    private static readonly string[] ClientOnlyJoined =
    [
        "gameui", "lobbyui", "globalui", "spectatorui", "spectatorrefs", "lobbyrefs",
        "globaltransition", "globalemoteassets", "sprayassets", "announcerpackassets", "deathstampassets",
    ];

    private static readonly HashSet<string> PreloadedPackages = new(StringComparer.OrdinalIgnoreCase)
    {
        "core", "engine", "startup", "gfxui", "ipdrv", "gameframework", "platformcommon",
        "windrv", "vivox", "tggame", "tgclient", "battlegame", "battleclient", "tggamecontent",
    };

    /// <summary>
    /// Normalized path inside the game install, or <c>null</c> when it does not start
    /// with one of the roots (excludes nested mod payloads under <c>.tempest/…</c>).
    /// </summary>
    public static string? GameRelative(string path)
    {
        var segments = path.Replace('\\', '/').Split('/', StringSplitOptions.RemoveEmptyEntries);
        if (segments.Length == 0 || !Roots.Contains(segments[0], StringComparer.OrdinalIgnoreCase))
            return null;

        return string.Join('/', segments).ToLowerInvariant();
    }

    /// <summary>The architecture an install runs, preferring Win64.</summary>
    public static BinaryArchitecture ArchitectureOfInstall(string install)
        => File.Exists(Path.Combine(install, "Binaries", "Win64", "Paladins.exe"))
            ? BinaryArchitecture.Win64
            : BinaryArchitecture.Win32;

    /// <summary>The architecture a manifest describes, preferring Win64 when both exist.</summary>
    public static BinaryArchitecture ArchitectureOfManifest(IEnumerable<string> paths)
    {
        var hasWin32 = false;
        foreach (var path in paths)
        {
            var relative = GameRelative(path);
            if (relative == "binaries/win64/paladins.exe")
                return BinaryArchitecture.Win64;
            if (relative == "binaries/win32/paladins.exe")
                hasWin32 = true;
        }

        return hasWin32 ? BinaryArchitecture.Win32 : BinaryArchitecture.Win64;
    }

    /// <summary>Whether a path relative to the game install belongs in the server folder.</summary>
    public static bool Keeps(string path, BinaryArchitecture architecture)
    {
        var relative = GameRelative(path);
        if (relative is null)
            return false;

        if (relative.StartsWith("binaries/", StringComparison.Ordinal))
        {
            var (folder, archFiles) = architecture == BinaryArchitecture.Win64
                ? ("binaries/win64/", Win64OnlyFiles)
                : ("binaries/win32/", Win32OnlyFiles);
            if (!relative.StartsWith(folder, StringComparison.Ordinal))
                return false;

            var name = relative[folder.Length..];
            return !name.Contains('/') && (CommonBinaryFiles.Contains(name) || archFiles.Contains(name));
        }

        if (CookedPrefix(relative) is { } cookedPrefix)
        {
            var name = relative[cookedPrefix.Length..];
            if (name.Contains('/'))
                return false;
            if (name.EndsWith(".upk", StringComparison.Ordinal))
                return !IsClientOnlyPackage(name);
            return name is "assembly.dat" or "behavior_trees.dat" or "mergedfileindexcache.bin";
        }

        if (relative.StartsWith("chaosgame/config/", StringComparison.Ordinal))
            return !relative.StartsWith("chaosgame/config/mods/", StringComparison.Ordinal)
                && relative != "chaosgame/config/tempest.toml";

        if (relative.StartsWith("chaosgame/localization/", StringComparison.Ordinal))
            return relative.StartsWith("chaosgame/localization/int/", StringComparison.Ordinal)
                || relative == "chaosgame/localization/wordfilter.dat";

        if (relative.StartsWith("engine/", StringComparison.Ordinal))
            return !relative.StartsWith("engine/localization/", StringComparison.Ordinal)
                || relative.StartsWith("engine/localization/int/", StringComparison.Ordinal);

        return false;
    }

    /// <summary>
    /// Whether a package is only loaded by a screen; maps and preloaded packages stay.
    /// The parts of the name between underscores count, not any run of letters: "Ruins" holds "ui".
    /// <c>client_only</c> in tempest-assets/src/server.rs is the same rule; both are tested on
    /// tempest-assets/data/client-only-packages.txt.
    /// </summary>
    public static bool IsClientOnlyPackage(string name)
    {
        var stem = Path.GetFileNameWithoutExtension(name).ToLowerInvariant();
        if (stem.StartsWith("lobbymap", StringComparison.Ordinal)
            || stem == "guidcache"
            || PreloadedPackages.Contains(stem)
            || IsMap(stem))
            return false;
        return stem.Split('_').Any(part => ClientOnlyPieces.Contains(part)
            || ClientOnlyPieces.Contains(part.TrimEnd('s'))
            || ClientOnlyJoined.Contains(part));
    }

    /// <summary>Whether a lower-case name is a map's: <c>&lt;name&gt;_p</c>, with a version after it or not.</summary>
    private static bool IsMap(string stem)
    {
        var name = stem.TrimEnd('0', '1', '2', '3', '4', '5', '6', '7', '8', '9');
        if (name.Length < stem.Length)
        {
            if (name.EndsWith("_v", StringComparison.Ordinal))
                name = name[..^2];
            else if (name.EndsWith('v'))
                name = name[..^1];
            else
                name = stem;
        }

        return name.EndsWith("_p", StringComparison.Ordinal);
    }

    /// <summary>Whether a package is one the engine loads at startup: the script packages and the ones they need.</summary>
    public static bool IsPreloadedPackage(string name) => PreloadedPackages.Contains(Path.GetFileNameWithoutExtension(name));

    private static string? CookedPrefix(string relative)
        => CookedPrefixes.FirstOrDefault(prefix => relative.StartsWith(prefix, StringComparison.Ordinal));

    /// <summary>Whether a path is a <c>.upk</c> package in a cooked folder.</summary>
    public static bool IsPackage(string path)
    {
        var relative = GameRelative(path);
        return relative is not null
            && CookedPrefix(relative) is not null
            && relative.EndsWith(".upk", StringComparison.Ordinal);
    }
}
