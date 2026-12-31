namespace Tempest.CLI;

public static class TempestPathUtility
{
    /// <summary>Steam AppId used to name Proton's compat data directory (protonfixes parses digits from the path).</summary>
    public const int SteamAppId = 444090;

    public static string GetGlobalKeysDirectory() =>
        Path.GetFullPath(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "com.lowrezstudio.tempest", "keys"));

    /// <summary>Shared directory storing V3 mod payloads reused across instances.
    /// <c>TEMPEST_MOD_STORE</c> overrides it (used by tests).</summary>
    public static string GetGlobalModStoreDirectory() =>
        Environment.GetEnvironmentVariable("TEMPEST_MOD_STORE") is { Length: > 0 } store
            ? Path.GetFullPath(store)
            : Path.GetFullPath(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "com.lowrezstudio.tempest", "mods"));

    /// <summary>Shared content-addressed cache for materialized V3 outputs (deltas and merged text/JSON).
    /// Keeps <c>.tempest/v3/</c> containing only manifest and metadata files.
    /// <c>TEMPEST_V3_CACHE</c> overrides it; when only <c>TEMPEST_MOD_STORE</c> is set (tests), lives under it.</summary>
    public static string GetGlobalV3CacheDirectory()
    {
        if (Environment.GetEnvironmentVariable("TEMPEST_V3_CACHE") is { Length: > 0 } cache)
            return Path.GetFullPath(cache);
        if (Environment.GetEnvironmentVariable("TEMPEST_MOD_STORE") is { Length: > 0 } store)
            return Path.GetFullPath(Path.Combine(store, ".cache"));
        return Path.GetFullPath(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "com.lowrezstudio.tempest", "cache", "v3"));
    }

    /// <summary>Directory inside the shared mod store for a <c>&lt;modId&gt;/&lt;hash16&gt;</c> store key.</summary>
    public static string GetStoreModDirectory(string storeKey)
    {
        var root = GetGlobalModStoreDirectory();
        var full = Path.GetFullPath(Path.Combine(root, storeKey));
        var prefix = Path.EndsInDirectorySeparator(root) ? root : root + Path.DirectorySeparatorChar;
        if (!full.StartsWith(prefix, StringComparison.Ordinal))
            throw new InvalidOperationException($"Invalid mod store key '{storeKey}'.");
        return full;
    }

    /// <summary>Private key `mod gen-key` writes and `mod sign` uses by default; TEMPEST_SIGNING_KEY overrides it.
    /// Tempest.Scripting/scripts/package.{sh,ps1} look in the same place.</summary>
    public static string GetDefaultSigningKeyPath() =>
        Environment.GetEnvironmentVariable("TEMPEST_SIGNING_KEY") is { Length: > 0 } key
            ? Path.GetFullPath(key)
            : Path.GetFullPath(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "com.lowrezstudio.tempest", "signing", "tempest.key"));

    public static string GetWinePrefixDirectory() =>
        Path.GetFullPath(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "com.lowrezstudio.tempest", "prefix"));

    /// <summary>STEAM_COMPAT_DATA_PATH for Proton launches; keeps Proton prefixes separate from system Wine ones.
    /// Ends with the Steam AppId because Proton's protonfixes extracts a game id from the path's digits.</summary>
    public static string GetProtonDataDirectory() =>
        Path.GetFullPath(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "com.lowrezstudio.tempest", $"prefix-proton-{SteamAppId}"));

    public static string GetLocalKeysDirectory(string resolvedGame) =>
        Path.Combine(resolvedGame, ".tempest", "keys");

    /// <param name="modsRoot">See <see cref="Mods.GameInstances.ModsRoot"/></param>
    public static string GetLocalModsDirectory(string modsRoot) =>
        Path.Combine(modsRoot, ".tempest", "mods");

    public static string GetLocalV2ModDirectory(string resolvedGame, string modId) =>
        Path.Combine(resolvedGame, ".tempest", "v2", "mods", modId);

    public static string GetLocalV2BackupPath(string resolvedGame, string relativePath) =>
        Path.Combine(resolvedGame, ".tempest", "v2", "backup", relativePath);

    public static string GetLocalV2BackupDirectory(string resolvedGame, string modId) =>
        Path.Combine(resolvedGame, ".tempest", "v2", "backup", modId);

    public static string GetLocalV2IniBackupPath(string resolvedGame, string modId, string relativePath) =>
        Path.Combine(resolvedGame, ".tempest", "v2", "ini-backup", modId, relativePath);

    public static string GetLocalV2IniBackupDirectory(string resolvedGame, string modId) =>
        Path.Combine(resolvedGame, ".tempest", "v2", "ini-backup", modId);

    public static string GetLocalV1ModDirectory(string resolvedGame, string modId) =>
        Path.Combine(resolvedGame, ".tempest", "v1", "mods", modId);

    public static string GetLocalV1BackupDirectory(string resolvedGame) =>
        Path.Combine(resolvedGame, ".tempest", "v1", "backup");

    public static string GetLocalV1BackupPath(string resolvedGame, string fileName) =>
        Path.Combine(resolvedGame, ".tempest", "v1", "backup", fileName);

    /// <param name="modsRoot">See <see cref="Mods.GameInstances.ModsRoot"/></param>
    public static string GetLocalV3Directory(string modsRoot) =>
        Path.Combine(modsRoot, ".tempest", "v3");

    /// <inheritdoc cref="GetLocalV3Directory"/>
    public static string GetLocalV3ManifestPath(string modsRoot) =>
        Path.Combine(modsRoot, ".tempest", "v3", "manifest.json");

    /// <inheritdoc cref="GetLocalV3Directory"/>
    public static string GetLocalV3PlanPath(string modsRoot) =>
        Path.Combine(modsRoot, ".tempest", "v3", "plan.json");

    /// <summary>Directory holding a mod's extracted package contents: shared store for V3,
    /// <c>.tempest/v2/mods/&lt;id&gt;</c> for V2, <c>.tempest/v1/mods/&lt;id&gt;</c> for V1.</summary>
    public static string GetModDirectory(string resolvedGame, Mods.ModRecord mod)
    {
        if (mod.IsV3)
        {
            if (!string.IsNullOrEmpty(mod.StoreKey)) return GetStoreModDirectory(mod.StoreKey);
            if (!string.IsNullOrEmpty(mod.StorePath)) return Path.GetFullPath(mod.StorePath);
        }
        return string.Equals(mod.Kind, "V2", StringComparison.OrdinalIgnoreCase)
            ? GetLocalV2ModDirectory(resolvedGame, mod.Id)
            : GetLocalV1ModDirectory(resolvedGame, mod.Id);
    }
}
