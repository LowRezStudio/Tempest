namespace Tempest.CLI.Mods;

public class ModRecord
{
    /// <summary>
    /// The newest <see cref="MetadataVersion"/> this Tempest writes. Raise it whenever a Tempest that
    /// does not know the change would break the mods by saving <c>mods.json</c>: it then refuses to
    /// (<see cref="ModLock"/>). 3 is the V3 loader.
    /// </summary>
    public const int CurrentMetadataVersion = 3;

    public string Id { get; set; } = string.Empty;
    public string Name { get; set; } = string.Empty;
    public string Author { get; set; } = "Unknown";
    public List<ModAuthor> Authors { get; set; } = [];
    public string Version { get; set; } = "1.0.0";
    public bool Enabled { get; set; } = true;
    public string Kind { get; set; } = string.Empty;
    public string OriginalPath { get; set; } = string.Empty;
    public List<string> InstalledFiles { get; set; } = [];
    public List<string> OwnedFiles { get; set; } = [];
    /// <summary>Game files this mod changes through deltas (<c>deltas/…tdelta</c> entries), rebuilt by <see cref="DeltaResolver"/>; absolute paths like <see cref="OwnedFiles"/>.</summary>
    public List<string> DeltaFiles { get; set; } = [];
    /// <summary>Lua source files included with this installed mod, relative to its installed mod directory.</summary>
    public List<string> LuaFiles { get; set; } = [];
    public int MetadataVersion { get; set; } = 1;
    public string Readme { get; set; } = string.Empty;
    public string ReadmeContent { get; set; } = string.Empty;
    /// <summary>Fingerprint of the key that signed the package (trusted, or untrusted and accepted); empty when unsigned.</summary>
    public string Signer { get; set; } = string.Empty;
    /// <summary>The mod's files matched its signed CHECKSUMS at the last launch (also set at install time).</summary>
    public bool Verified { get; set; }
    /// <summary>SHA-256 of the mod folder's CHECKSUMS content when it was last verified; pins it against being swapped out.</summary>
    public string ManifestHash { get; set; } = string.Empty;
    /// <summary>SHA-256 of the package the mod was installed from; empty on mods installed before it was kept.</summary>
    public string PackageHash { get; set; } = string.Empty;
    /// <summary>`[mod].dependencies` of the manifest at install time; "tempest" entries are the launcher version requirement.</summary>
    public List<ModDependency> Dependencies { get; set; } = [];
    /// <summary>`[mod].side` of the manifest (<see cref="ModSide"/>); empty when it does not say.</summary>
    public string Side { get; set; } = string.Empty;
    /// <summary>`[mod].incompatible` of the manifest at install time.</summary>
    public List<ModDependency> Incompatible { get; set; } = [];
    public ModDeprecation? Deprecated { get; set; }
    /// <summary>When the mod was first installed (UTC). Updates and reinstalls keep it, so the list stays in the order mods were added.</summary>
    public DateTime? InstalledAt { get; set; }
    /// <summary>Explicit V3 load order (0 = top of list / highest priority). Null on legacy V1/V2 mods.</summary>
    public int? LoadOrder { get; set; }
    /// <summary>Loader mode: empty for legacy V1/V2 direct replacement, <c>"V3"</c> for runtime redirection via <c>.tempest/v3/</c>.</summary>
    public string Loader { get; set; } = string.Empty;
    /// <summary>Content-addressed key inside the shared mod store (<c>&lt;modId&gt;/&lt;hash16&gt;</c>) for V3 mods.</summary>
    public string StoreKey { get; set; } = string.Empty;
    /// <summary>Resolved absolute path to the mod's shared store directory (populated on load for V3 mods and read by Tempest.Scripting).</summary>
    public string StorePath { get; set; } = string.Empty;
    [System.Text.Json.Serialization.JsonIgnore]
    public bool IsV3 => string.Equals(Loader, "V3", StringComparison.OrdinalIgnoreCase);
}

public class ModConflictInfo
{
    public string ModId { get; set; } = string.Empty;
    public string ModName { get; set; } = string.Empty;
    public string ModVersion { get; set; } = string.Empty;
    public List<string> ConflictingFiles { get; set; } = [];
    public bool IsSameMod { get; set; } = false;
    /// <summary>One of the two manifests names the other as incompatible; <see cref="ConflictingFiles"/> can be empty then.</summary>
    public bool Incompatible { get; set; }
}

/// <summary>`tempest mod check`: what made a mod and whether it is of today's format.</summary>
public class ModCheckResult
{
    public bool Success { get; set; }
    public string? Error { get; set; }
    public bool Current { get; set; }
    public List<string> Reasons { get; set; } = [];
    public ModBuild? Build { get; set; }
}

/// <summary>What <c>mod upgrade --json</c> prints.</summary>
public class ModUpgradeResult
{
    public bool Success { get; set; }
    public string? Error { get; set; }
    public string? Output { get; set; }
    /// <summary>The mod's size and the new package's, in bytes.</summary>
    public long Before { get; set; }
    public long After { get; set; }
    public bool Signed { get; set; }
    /// <summary>Per game file: <c>file</c>, <c>from</c>, <c>result</c> (delta, kept, left out), <c>before</c>, <c>after</c>, <c>why</c> (upk's report).</summary>
    public System.Text.Json.JsonElement? Files { get; set; }
    /// <summary>Objects several deltas use, stored once in <c>shared/</c>.</summary>
    public long SharedBytes { get; set; }
}

public class ModInstallResult
{
    internal HashSet<string> DeltaTargetsToResolve { get; set; } = new(StringComparer.OrdinalIgnoreCase);
    public bool Success { get; set; }
    public string Message { get; set; } = string.Empty;
    public ModRecord? Mod { get; set; }
    public bool Conflict { get; set; }
    public bool IsModConflict { get; set; }
    /// <summary>True when the conflict can be resolved by choosing load priority (<c>--priority above|below</c>) while keeping both mods installed.</summary>
    public bool SupportsPriority { get; set; }
    /// <summary>Code signed by a key that is not trusted: install again with allowUntrusted once the user agrees.</summary>
    public bool Unverified { get; set; }
    /// <summary>Who signed an <see cref="Unverified"/> mod, "user id [fingerprint]".</summary>
    public string? Signer { get; set; }
    /// <summary>The published key lists could not be reached, so only the built-in keys were trusted.</summary>
    public bool KeyListOffline { get; set; }
    public List<ModConflictInfo>? ConflictingMods { get; set; }
    public string? NewModName { get; set; }
    /// <summary>The mod was installed, but these dependencies are not installed and enabled (or not at a version that fits); the launcher offers to install them.</summary>
    public List<ModDependency>? MissingDependencies { get; set; }
    /// <summary>The install was refused because the package needs this Tempest version (its "tempest" dependency) and the running one is older.</summary>
    public string? TempestRequired { get; set; }
    /// <summary>Repository dependencies installed along with the mod (`mod install &lt;id&gt;`), as "id@version".</summary>
    public List<string>? InstalledDependencies { get; set; }
    /// <summary>Refused before anything was written: files the install would overwrite or delete are held open by another process (usually the running game). The launcher queues the install and retries once the game has closed.</summary>
    public bool FilesInUse { get; set; }
    /// <summary>The files of a <see cref="FilesInUse"/> refusal, relative to the game folder.</summary>
    public List<string>? LockedFiles { get; set; }
    /// <summary>`mod install --defer`: every check passed (trust, conflicts, checksums, files in use), but nothing was written. The launcher queues it while the game runs.</summary>
    public bool Deferred { get; set; }
    /// <summary>A <see cref="Deferred"/> mod that only needs the game's scripting runtime to reload it, so it can install while the game runs.</summary>
    public bool HotReloadable { get; set; }
}

public class ModListResult
{
    public List<ModRecord> Mods { get; set; } = [];
}

/// <summary>Result of <c>tempest mod reorder &lt;game&gt; &lt;order&gt;</c>.</summary>
public class ModReorderResult
{
    public bool Success { get; set; }
    public string Message { get; set; } = string.Empty;
    public List<ModRecord> Mods { get; set; } = [];
}

public class ModBulkResult
{
    public List<ModInstallResult> Results { get; set; } = [];
}

/// <summary>Result of <c>tempest mod migrate &lt;game&gt;</c>.</summary>
public class ModMigrationResult
{
    public bool Success { get; set; }
    public string Message { get; set; } = string.Empty;
    public int MigratedCount { get; set; }
    public int ReusedFromStoreCount { get; set; }
    public int RestoredFiles { get; set; }
    public int ManifestFiles { get; set; }
    public List<string> Warnings { get; set; } = [];
}

/// <summary>Result of <c>tempest mod v3-status &lt;game&gt;</c>.</summary>
public class ModV3StatusResult
{
    /// <summary><c>"empty"</c>, <c>"v3"</c>, <c>"v2"</c>, or <c>"mixed"</c>.</summary>
    public string Mode { get; set; } = "empty";
    public int V1Count { get; set; }
    public int V2Count { get; set; }
    public int V3Count { get; set; }
    public bool CanMigrate { get; set; }
    public int ManifestFiles { get; set; }
    public string StoreDirectory { get; set; } = string.Empty;
}

/// <summary>Result of <c>tempest mod store-prune</c>.</summary>
public class ModStorePruneResult
{
    public bool Success { get; set; }
    public int RemovedCount { get; set; }
    public string StoreDirectory { get; set; } = string.Empty;
    public string Message { get; set; } = string.Empty;
}
