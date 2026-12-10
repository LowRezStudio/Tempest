using System.IO.Compression;
using System.Text;
using System.Text.RegularExpressions;
using Tomlyn;
using Tomlyn.Model;

namespace Tempest.CLI.Mods;

/// <summary>
/// The <c>[build]</c> table of a mod's <c>manifest.toml</c> (mod format 3): what made the package and
/// how it ships the game files it changes. The tool that made the mod folder writes <c>tool</c> and
/// <c>tool_version</c> (the Studio's cooker, <c>mod upgrade</c>); <c>tempest mod pack</c> fills in the
/// rest from the files it packs. Readers never trust the declared facts: <see cref="Inspect"/>
/// derives them from the package again, and <see cref="Check"/> judges a mod on those.
/// </summary>
public sealed class ModBuild
{
    /// <summary>The mod format a package with a <c>[build]</c> table is. 1: a bare game file; 2: a <c>.tempest</c> package without one.</summary>
    public const int CurrentFormat = 3;

    /// <summary>
    /// From this day, installing an outdated mod is refused unless the user allows it
    /// (<c>--allow-outdated</c>); before it, the install goes through with a warning.
    /// </summary>
    public static readonly DateTime RefuseOutdatedFrom = new(2027, 1, 11, 0, 0, 0, DateTimeKind.Utc);

    /// <summary>Game file kinds <c>upk</c> makes deltas of: shipping one whole replaces the game's copy and conflicts with every other mod changing it.</summary>
    public static readonly string[] DeltaKinds = [".upk", ".u", ".umap", ".pck", ".dat"];

    public int Format { get; set; } = 2;
    /// <summary>What made the mod folder: <c>tempest-studio</c>, <c>tempest-upgrade</c>, <c>tempest-launcher</c>, or <c>unknown</c> (packed by hand).</summary>
    public string Tool { get; set; } = "unknown";
    public string? ToolVersion { get; set; }
    /// <summary>The tool a <c>tempest-upgrade</c> package was made with before it was upgraded.</summary>
    public string? UpgradedFrom { get; set; }
    /// <summary>The <c>tempest</c> CLI that packed it.</summary>
    public string? PackedBy { get; set; }
    /// <summary>Game files changed by delta (<c>deltas/…tdelta</c>).</summary>
    public int Deltas { get; set; }
    /// <summary><c>files/</c> entries of a kind deltas exist for (<see cref="DeltaKinds"/>), shipped whole.</summary>
    public List<string> WholeFiles { get; set; } = [];
    /// <summary>The newest <c>.tdelta</c> version in the package (0: none).</summary>
    public int DeltaVersion { get; set; }
    /// <summary>How its deltas and shared objects are compressed: <c>lzma</c>, <c>zstd</c>, <c>mixed</c> or <c>none</c>.</summary>
    public string Compression { get; set; } = "none";
    /// <summary>Shared object files (<c>shared/*.tobj</c>).</summary>
    public int SharedObjects { get; set; }

    /// <summary>A package's entries: path inside the mod (forward slashes) and how to read it.</summary>
    public sealed record Entry(string Path, Func<Stream> Open);

    public static IEnumerable<Entry> EntriesOf(ZipArchive archive) =>
        archive.Entries.Where(e => !string.IsNullOrEmpty(e.Name)).Select(e => new Entry(e.FullName.Replace('\\', '/'), () => e.Open()));

    public static IEnumerable<Entry> EntriesOf(string folder) =>
        Directory.GetFiles(folder, "*", SearchOption.AllDirectories).Select(f => new Entry(System.IO.Path.GetRelativePath(folder, f).Replace('\\', '/'), () => File.OpenRead(f)));

    /// <summary>
    /// The build of a package: the declared tool from its manifest, everything else read from its
    /// files. <paramref name="manifest"/> is the manifest's text.
    /// </summary>
    public static ModBuild Inspect(string manifest, IEnumerable<Entry> entries)
    {
        var b = Declared(manifest);
        var kinds = new HashSet<string>();
        foreach (var e in entries)
        {
            if (e.Path.StartsWith("deltas/", StringComparison.OrdinalIgnoreCase) && e.Path.EndsWith(".tdelta", StringComparison.OrdinalIgnoreCase))
            {
                b.Deltas++;
                using var s = e.Open();
                var (version, kind) = ReadDelta(s);
                b.DeltaVersion = Math.Max(b.DeltaVersion, version);
                if (kind != null) kinds.Add(kind);
            }
            else if (e.Path.StartsWith("shared/", StringComparison.OrdinalIgnoreCase) && e.Path.EndsWith(".tobj", StringComparison.OrdinalIgnoreCase))
            {
                b.SharedObjects++;
                using var s = e.Open();
                if (Kind(ReadUpTo(s, 6)) is { } kind) kinds.Add(kind);
            }
            else if (e.Path.StartsWith("files/", StringComparison.OrdinalIgnoreCase) && DeltaKinds.Contains(System.IO.Path.GetExtension(e.Path).ToLowerInvariant()))
            {
                b.WholeFiles.Add(e.Path["files/".Length..]);
            }
        }
        b.Compression = kinds.Count switch { 0 => "none", 1 => kinds.First(), _ => "mixed" };
        return b;
    }

    /// <summary>
    /// The build of a mod file as the installer gets it: a <c>.tempest</c> / <c>.zip</c> package with a
    /// manifest, else a game file of the first mod format (format 1).
    /// </summary>
    public static ModBuild InspectFile(string modFile)
    {
        try
        {
            using var zip = ZipFile.OpenRead(modFile);
            if (zip.GetEntry("manifest.toml") is { } entry)
            {
                using var r = new StreamReader(entry.Open());
                return Inspect(r.ReadToEnd(), EntriesOf(zip));
            }
        }
        catch (InvalidDataException)
        {
            // Not a zip: a bare game file.
        }
        return new ModBuild { Format = 1 };
    }

    /// <summary>The <c>[build]</c> table as written in <paramref name="manifest"/> (format 2 without one).</summary>
    public static ModBuild Declared(string manifest)
    {
        var b = new ModBuild();
        try
        {
            var model = TomlSerializer.Deserialize<TomlTable>(manifest, ModTomlContext.Default.TomlTable);
            if (model != null && model.TryGetValue("build", out var o) && o is TomlTable t)
            {
                b.Format = t.TryGetValue("format", out var f) && f is long n ? (int)n : CurrentFormat;
                if (t.TryGetValue("tool", out var tool) && tool?.ToString() is { Length: > 0 } name) b.Tool = name;
                if (t.TryGetValue("tool_version", out var v)) b.ToolVersion = v?.ToString();
                if (t.TryGetValue("upgraded_from", out var u)) b.UpgradedFrom = u?.ToString();
                if (t.TryGetValue("packed_by", out var p)) b.PackedBy = p?.ToString();
            }
        }
        catch
        {
            // An unreadable manifest is reported by the installer; here it is simply undeclared.
        }
        return b;
    }

    /// <summary>A delta's version and how its mini package is compressed.</summary>
    private static (int Version, string? Kind) ReadDelta(Stream s)
    {
        var head = ReadUpTo(s, 12);
        if (head.Length < 12 || Encoding.ASCII.GetString(head, 0, 4) != "TDLT") return (0, null);
        var version = BitConverter.ToInt32(head, 4);
        var json = BitConverter.ToInt32(head, 8);
        Skip(s, json);
        var len = ReadUpTo(s, 4);
        if (len.Length < 4 || BitConverter.ToInt32(len, 0) == 0) return (version, null);
        return (version, Kind(ReadUpTo(s, 6)));
    }

    private static string? Kind(byte[] magic) => magic switch
    {
        [0xFD, (byte)'7', (byte)'z', (byte)'X', (byte)'Z', 0, ..] => "lzma",
        [0x28, 0xB5, 0x2F, 0xFD, ..] => "zstd",
        _ => null,
    };

    private static byte[] ReadUpTo(Stream s, int n)
    {
        var buf = new byte[n];
        var got = 0;
        while (got < n)
        {
            var r = s.Read(buf, got, n - got);
            if (r <= 0) break;
            got += r;
        }
        return got == n ? buf : buf[..got];
    }

    private static void Skip(Stream s, int n)
    {
        var buf = new byte[Math.Min(n, 1 << 16)];
        while (n > 0)
        {
            var r = s.Read(buf, 0, Math.Min(n, buf.Length));
            if (r <= 0) return;
            n -= r;
        }
    }

    /// <summary>
    /// Whether the mod is up to date, and why not. Outdated: made before mod format 3 (no build
    /// information: an older Tempest, or a bare game file of the first format), or game files
    /// shipped whole that a delta could carry: when <paramref name="gameFolder"/> is given, only
    /// files the game has count (a new package is not a change of the game's); <c>mod upgrade</c>
    /// output is exempt, since it keeps a file whole only when no delta of it works or is smaller.
    /// </summary>
    public (bool Current, List<string> Reasons) Check(string? gameFolder = null)
    {
        var reasons = new List<string>();
        if (Format < CurrentFormat)
            reasons.Add(Format <= 1
                ? "it is a game file of the first mod format, not a Tempest mod package"
                : "it was made with an older Tempest (it has no build information)");
        if (!string.Equals(Tool, "tempest-upgrade", StringComparison.OrdinalIgnoreCase))
        {
            var replaced = gameFolder == null ? [] : WholeFiles.Where(f => File.Exists(GamePath.Resolve(gameFolder, f))).ToList();
            if (replaced.Count > 0)
                reasons.Add($"it replaces {(replaced.Count == 1 ? "a game file" : $"{replaced.Count} game files")} whole ({string.Join(", ", replaced.Take(3).Select(System.IO.Path.GetFileName))}{(replaced.Count > 3 ? ", …" : "")}) instead of shipping a delta");
        }
        return (reasons.Count == 0, reasons);
    }

    /// <summary>The <c>[build]</c> table as TOML.</summary>
    public string ToToml()
    {
        static string Q(string s) => "\"" + s.Replace("\\", "\\\\").Replace("\"", "\\\"") + "\"";
        var w = new StringBuilder();
        w.Append("[build]\n");
        w.Append("# What made this package and how it ships the game files it changes (mod format 3).\n");
        w.Append("# Written by the tools; launchers and the mod repository read it again from the files.\n");
        w.Append($"format = {CurrentFormat}\n");
        w.Append($"tool = {Q(Tool)}\n");
        if (!string.IsNullOrEmpty(ToolVersion)) w.Append($"tool_version = {Q(ToolVersion)}\n");
        if (!string.IsNullOrEmpty(UpgradedFrom)) w.Append($"upgraded_from = {Q(UpgradedFrom)}\n");
        if (!string.IsNullOrEmpty(PackedBy)) w.Append($"packed_by = {Q(PackedBy)}\n");
        w.Append($"deltas = {Deltas}\n");
        w.Append($"whole_files = {WholeFiles.Count}\n");
        w.Append($"delta_version = {DeltaVersion}\n");
        w.Append($"compression = {Q(Compression)}\n");
        w.Append($"shared_objects = {SharedObjects}\n");
        return w.ToString();
    }

    /// <summary><paramref name="manifest"/> with its <c>[build]</c> table replaced by (or ending with) this one; the rest is kept as written.</summary>
    public string WriteInto(string manifest)
    {
        var lines = manifest.Replace("\r\n", "\n").Split('\n').ToList();
        var start = lines.FindIndex(l => Regex.IsMatch(l, @"^\s*\[build\]\s*(#.*)?$"));
        if (start >= 0)
        {
            var end = lines.FindIndex(start + 1, l => Regex.IsMatch(l, @"^\s*\[\[?[^\]]+\]\]?\s*(#.*)?$"));
            lines.RemoveRange(start, (end < 0 ? lines.Count : end) - start);
        }
        var text = string.Join("\n", lines).TrimEnd('\n', ' ');
        return text + "\n\n" + ToToml();
    }
}
