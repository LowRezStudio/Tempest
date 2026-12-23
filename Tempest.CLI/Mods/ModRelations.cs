namespace Tempest.CLI.Mods;

/// <summary>
/// Where a mod has to be installed, <c>[mod].side</c> in manifest.toml. The values are the
/// repository's and the Rift server's too.
/// </summary>
public static class ModSide
{
    public const string Client = "client";
    public const string Server = "server";
    public const string Both = "both";

    /// <summary>The side as written in a manifest, or null when it is not one of the three.</summary>
    public static string? Parse(string? text) => text?.Trim().ToLowerInvariant() switch
    {
        Client => Client,
        Server => Server,
        Both => Both,
        _ => null,
    };
}

/// <summary><c>[mod].deprecated</c>: the author asks players to stop using the mod.</summary>
public class ModDeprecation
{
    /// <summary>The id of the mod to use instead; empty when there is none.</summary>
    public string Replacement { get; set; } = string.Empty;
    public string Reason { get; set; } = string.Empty;
}

/// <summary><c>[mod].incompatible</c>: mods that must not be enabled together, whichever of the two names the other.</summary>
public static class ModIncompatibility
{
    /// <summary>The enabled mods of <paramref name="installed"/> that a mod cannot run with.</summary>
    public static List<ModRecord> Find(string id, string version, IReadOnlyCollection<ModDependency> incompatible, IEnumerable<ModRecord> installed) =>
        installed
            .Where(m => m.Enabled && !string.Equals(m.Id, id, StringComparison.OrdinalIgnoreCase)
                        && (Names(incompatible, m.Id, m.Version) || Names(m.Incompatible, id, version)))
            .ToList();

    private static bool Names(IEnumerable<ModDependency> entries, string id, string version) =>
        entries.Any(e => string.Equals(e.Id, id, StringComparison.OrdinalIgnoreCase) && SemverRange.Satisfies(version, e.Requirement));
}
