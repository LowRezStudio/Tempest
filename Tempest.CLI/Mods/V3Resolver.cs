using System.Diagnostics;
using System.Globalization;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace Tempest.CLI.Mods;

/// <summary>
/// Builds <c>.tempest/v3/plan.json</c> for all enabled V3 mods and invokes
/// <c>upk v3 resolve &lt;plan.json&gt;</c> to generate <c>.tempest/v3/manifest.json</c>
/// and materialize merged/delta outputs into the shared content-addressed cache.
/// </summary>
public static class V3Resolver
{
    public static readonly string[] LocExtensions =
    [
        ".int", ".fra", ".esn", ".pol", ".rus", ".deu", ".ita", ".jpn",
        ".kor", ".ptb", ".chn", ".cht", ".tur", ".loc"
    ];

    public sealed class Report
    {
        public int Total { get; set; }
        public int Rebuilt { get; set; }
        public int Cached { get; set; }
        public int Passthrough { get; set; }
        public int Removed { get; set; }
        public List<string> Warnings { get; } = [];
        public List<string> Drift { get; } = [];
        public List<string> Merged { get; } = [];
        public List<string> Errors { get; } = [];
    }

    /// <summary>Whether <paramref name="path"/> is a UE3 localization file handled by the <c>loc</c> resolver.</summary>
    public static bool IsLocExtension(string path)
    {
        var ext = Path.GetExtension(path);
        return LocExtensions.Any(e => string.Equals(e, ext, StringComparison.OrdinalIgnoreCase));
    }

    /// <summary>Whether <paramref name="path"/> is a format that merges cleanly across multiple mods without whole-file conflicts.</summary>
    public static bool IsMergeableExtension(string path)
    {
        var ext = Path.GetExtension(path);
        return string.Equals(ext, ".ini", StringComparison.OrdinalIgnoreCase)
            || string.Equals(ext, ".jsonpatch", StringComparison.OrdinalIgnoreCase)
            || IsLocExtension(path);
    }

    /// <summary>Classify a package-relative path into <c>(kind, gameRelativeTarget)</c> for the V3 plan, or null if not a game-file entry.</summary>
    public static (string Kind, string Target)? ClassifyEntry(string packageRelativePath)
    {
        var rel = packageRelativePath.Replace('\\', '/');
        if (rel.StartsWith("files/", StringComparison.OrdinalIgnoreCase))
        {
            var inner = rel["files/".Length..];
            if (string.IsNullOrWhiteSpace(inner)) return null;
            var ext = Path.GetExtension(inner).ToLowerInvariant();
            if (ext == ".ini") return ("ini", inner);
            if (ext == ".jsonpatch") return ("json-patch", inner[..^".jsonpatch".Length] + ".json");
            if (IsLocExtension(inner)) return ("loc", inner);
            return ("file", inner);
        }
        if (rel.StartsWith("deltas/", StringComparison.OrdinalIgnoreCase))
        {
            if (DeltaResolver.TargetOf(rel) is { } tdeltaTarget)
                return ("delta", tdeltaTarget);
            var inner = rel["deltas/".Length..];
            if (inner.EndsWith(".json", StringComparison.OrdinalIgnoreCase))
                return ("json-patch", inner);
        }
        return null;
    }

    /// <summary>True when <c>.tempest/v3/manifest.json</c> exists and lists at least one redirected file.</summary>
    public static bool HasActiveManifest(string modsRoot)
    {
        try
        {
            var path = TempestPathUtility.GetLocalV3ManifestPath(modsRoot);
            if (!File.Exists(path)) return false;
            using var doc = JsonDocument.Parse(File.ReadAllText(path));
            return doc.RootElement.TryGetProperty("files", out var files)
                && files.ValueKind == JsonValueKind.Array
                && files.GetArrayLength() > 0;
        }
        catch
        {
            return false;
        }
    }

    /// <summary>Read <c>.tempest/v3/manifest.json</c> as a case-insensitive map of game-relative path -> absolute target file path.</summary>
    public static Dictionary<string, string> ReadManifestTargets(string modsRoot)
    {
        var result = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        try
        {
            var path = TempestPathUtility.GetLocalV3ManifestPath(modsRoot);
            if (!File.Exists(path)) return result;
            using var doc = JsonDocument.Parse(File.ReadAllText(path));
            if (!doc.RootElement.TryGetProperty("files", out var files) || files.ValueKind != JsonValueKind.Array)
                return result;
            foreach (var item in files.EnumerateArray())
            {
                var virt = item.TryGetProperty("virtual", out var v) ? v.GetString() : null;
                var target = item.TryGetProperty("target", out var t) ? t.GetString() : null;
                if (!string.IsNullOrEmpty(virt) && !string.IsNullOrEmpty(target))
                    result[virt.Replace('\\', '/')] = target;
            }
        }
        catch
        {
            // Ignore unreadable manifests; callers fall back to pristine files.
        }
        return result;
    }

    /// <summary>Generate <c>.tempest/v3/plan.json</c> and run <c>upk v3 resolve</c>.</summary>
    public static async Task<Report> ResolveAsync(
        string gamePath,
        Action<double, string>? progress = null,
        IReadOnlyList<ModRecord>? installedMods = null,
        IReadOnlyDictionary<string, AdoptedTarget>? adopted = null)
    {
        var report = new Report();
        try
        {
            var resolvedGame = GameFolderResolver.Resolve(gamePath);
            var modsRoot = GameInstances.ModsRoot(gamePath);
            var v3Dir = TempestPathUtility.GetLocalV3Directory(modsRoot);
            var planPath = TempestPathUtility.GetLocalV3PlanPath(modsRoot);
            var cacheDir = TempestPathUtility.GetGlobalV3CacheDirectory();
            var previousTargets = ReadManifestTargets(modsRoot).Values.ToList();
            Directory.CreateDirectory(v3Dir);

            var mods = installedMods ?? (File.Exists(ModCommands.GetMetadataPath(gamePath)) ? ModCommands.LoadMetadata(gamePath) : []);
            var enabledV3 = ModCommands.OrderForV3Apply(mods);

            var planMods = new List<PlanMod>();
            foreach (var mod in enabledV3)
            {
                var storeDir = TempestPathUtility.GetModDirectory(resolvedGame, mod);
                if (!Directory.Exists(storeDir))
                {
                    report.Errors.Add($"'{mod.Name}': its store directory '{storeDir}' is missing");
                    continue;
                }
                var entries = new List<PlanEntry>();
                foreach (var folderName in (ReadOnlySpan<string>)["files", "deltas"])
                {
                    var folder = Path.Combine(storeDir, folderName);
                    if (!Directory.Exists(folder)) continue;
                    foreach (var file in Directory.EnumerateFiles(folder, "*", SearchOption.AllDirectories).Order(StringComparer.OrdinalIgnoreCase))
                    {
                        var rel = Path.GetRelativePath(storeDir, file).Replace('\\', '/');
                        var classified = ClassifyEntry(rel);
                        if (classified == null) continue;
                        var canonicalTarget = GamePath.Canonical(resolvedGame, classified.Value.Target);
                        entries.Add(new PlanEntry(classified.Value.Kind, canonicalTarget, file));
                    }
                }
                planMods.Add(new PlanMod(mod.Id, mod.Name, mod.Version, storeDir, entries));
            }

            if (report.Errors.Count > 0) return report;

            // Tempest Scripting reads the mod list from the game folder: redirect it to this instance's.
            if (modsRoot != resolvedGame && planMods.Count > 0)
                planMods.Add(new PlanMod("tempest", "Tempest", "", modsRoot, [new PlanEntry("file", ".tempest/mods/mods.json", ModCommands.GetMetadataPath(gamePath))]));

            var ram = GC.GetGCMemoryInfo().TotalAvailableMemoryBytes;
            const long GiB = 1L << 30;
            var parallel = ram >= 24 * GiB
                ? Math.Clamp(Environment.ProcessorCount / 2, 2, 4)
                : ram >= 12 * GiB ? 2 : 1;
            var adoptedDict = adopted is { Count: > 0 }
                ? new Dictionary<string, AdoptedTarget>(adopted, StringComparer.OrdinalIgnoreCase)
                : null;
            var plan = new V3Plan(
                Version: 1,
                GameRoot: resolvedGame,
                V3Dir: v3Dir,
                CacheDir: cacheDir,
                Parallel: parallel,
                SharedBudget: ram >= 24 * GiB ? 4 * GiB : ram >= 12 * GiB ? 2 * GiB : 1 * GiB,
                Mods: planMods,
                Adopted: adoptedDict);

            var planJson = JsonSerializer.Serialize(plan, V3PlanJsonContext.Default.V3Plan);
            ModCommands.WriteAtomic(planPath, planJson);

            var psi = new ProcessStartInfo(DeltaResolver.FindUpk())
            {
                RedirectStandardError = true,
                RedirectStandardOutput = true,
                UseShellExecute = false,
                CreateNoWindow = true,
            };
            psi.ArgumentList.Add("v3");
            psi.ArgumentList.Add("resolve");
            psi.ArgumentList.Add(planPath);

            using var process = Process.Start(psi) ?? throw new Exception("could not start upk");
            var stderrTask = process.StandardError.ReadToEndAsync();
            while (await process.StandardOutput.ReadLineAsync() is { } line)
            {
                JsonDocument doc;
                try { doc = JsonDocument.Parse(line); }
                catch (JsonException) { continue; }
                using (doc)
                {
                    var e = doc.RootElement;
                    string Text(string name) => e.TryGetProperty(name, out var v) ? v.GetString() ?? "" : "";
                    switch (Text("event"))
                    {
                        case "progress":
                            var frac = e.TryGetProperty("fraction", out var f) && f.TryGetDouble(out var d) ? d : 0;
                            var stage = Text("stage");
                            var target = Path.GetFileName(Text("target"));
                            progress?.Invoke(frac, stage switch
                            {
                                "scan" => "Scanning game files",
                                "classes" => "Loading the game's classes",
                                "open" => $"Reading {target}",
                                "apply" => $"Resolving {target}",
                                "save" => $"Writing {target}",
                                _ => "Done",
                            });
                            break;
                        case "warning":
                            report.Warnings.Add($"{Text("target")}: {Text("text")}");
                            break;
                        case "drift":
                            report.Drift.Add($"{Text("target")}: {Text("text")}");
                            break;
                        case "merged":
                            report.Merged.Add($"{Text("target")}: {Text("text")}");
                            break;
                        case "error":
                            report.Errors.Add($"{Text("target")}: {Text("message")}");
                            break;
                        case "done":
                            report.Total = e.TryGetProperty("total", out var tot) ? tot.GetInt32() : 0;
                            report.Rebuilt = e.TryGetProperty("rebuilt", out var reb) ? reb.GetInt32() : 0;
                            report.Cached = e.TryGetProperty("cached", out var cac) ? cac.GetInt32() : 0;
                            report.Passthrough = e.TryGetProperty("passthrough", out var pass) ? pass.GetInt32() : 0;
                            report.Removed = e.TryGetProperty("removed", out var rem) ? rem.GetInt32() : 0;
                            break;
                    }
                }
            }
            await process.WaitForExitAsync();
            var stderr = await stderrTask;
            if (process.ExitCode != 0 && report.Errors.Count == 0)
            {
                report.Errors.Add(stderr.Split('\n').LastOrDefault(l => l.Contains("error", StringComparison.OrdinalIgnoreCase))?.Trim()
                    ?? $"upk v3 resolve exited with code {process.ExitCode}");
            }
            if (report.Errors.Count == 0 && previousTargets.Count > 0)
            {
                var currentTargets = new HashSet<string>(ReadManifestTargets(modsRoot).Values, StringComparer.OrdinalIgnoreCase);
                var cachePrefix = Path.EndsInDirectorySeparator(cacheDir) ? cacheDir : cacheDir + Path.DirectorySeparatorChar;
                var dropped = previousTargets
                    .Where(p => p.StartsWith(cachePrefix, StringComparison.OrdinalIgnoreCase) && !currentTargets.Contains(p))
                    .ToList();
                if (dropped.Count > 0)
                    await ModStore.PruneUnreferencedCachePathsAsync(dropped, modsRoot);
            }
        }
        catch (Exception ex)
        {
            report.Errors.Add($"could not resolve v3 manifest: {ex.Message}");
        }
        return report;
    }

    public static async Task<Report> ResolveAndReportAsync(
        string gamePath,
        bool requireSuccess = false,
        IReadOnlyList<ModRecord>? installedMods = null,
        IReadOnlyDictionary<string, AdoptedTarget>? adopted = null,
        Action<double, string>? progress = null)
    {
        var report = await ResolveAsync(
            gamePath,
            progress ?? ((fraction, what) => Console.Error.WriteLine(string.Create(CultureInfo.InvariantCulture, $"[progress] {Math.Floor(fraction * 100)}% {what}"))),
            installedMods,
            adopted);
        if (report.Rebuilt > 0 || report.Removed > 0)
            await Console.Error.WriteLineAsync($"[v3] manifest ready: {report.Total} file(s) ({report.Rebuilt} rebuilt, {report.Cached} cached, {report.Passthrough} passthrough, {report.Removed} removed)");
        foreach (var d in report.Drift) await Console.Error.WriteLineAsync($"[v3] note: {d}");
        foreach (var m in report.Merged) await Console.Error.WriteLineAsync($"[v3] merged: {m}");
        foreach (var w in report.Warnings) await Console.Error.WriteLineAsync($"Warning: {w}");
        foreach (var e in report.Errors) await Console.Error.WriteLineAsync($"Error: {e}");
        if (requireSuccess && report.Errors.Count > 0)
            throw new IOException(string.Join(Environment.NewLine, report.Errors));
        return report;
    }

    public sealed record AdoptedDelta(
        [property: JsonPropertyName("source")] string Source,
        [property: JsonPropertyName("len")] long Len,
        [property: JsonPropertyName("hash")] string Hash);

    public sealed record AdoptedTarget(
        [property: JsonPropertyName("resolver")] string Resolver,
        [property: JsonPropertyName("baseLen")] long BaseLen,
        [property: JsonPropertyName("baseHash")] string BaseHash,
        [property: JsonPropertyName("outLen")] long OutLen,
        [property: JsonPropertyName("outHash")] string OutHash,
        [property: JsonPropertyName("deltas")] List<AdoptedDelta> Deltas,
        [property: JsonPropertyName("sourcePath"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? SourcePath = null);

    internal sealed record V3Plan(
        [property: JsonPropertyName("version")] int Version,
        [property: JsonPropertyName("gameRoot")] string GameRoot,
        [property: JsonPropertyName("v3Dir")] string V3Dir,
        [property: JsonPropertyName("cacheDir")] string CacheDir,
        [property: JsonPropertyName("parallel")] int Parallel,
        [property: JsonPropertyName("sharedBudget")] long SharedBudget,
        [property: JsonPropertyName("mods")] List<PlanMod> Mods,
        [property: JsonPropertyName("adopted"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] Dictionary<string, AdoptedTarget>? Adopted = null);

    internal sealed record PlanMod(
        [property: JsonPropertyName("id")] string Id,
        [property: JsonPropertyName("name")] string Name,
        [property: JsonPropertyName("version")] string Version,
        [property: JsonPropertyName("storeDir")] string StoreDir,
        [property: JsonPropertyName("entries")] List<PlanEntry> Entries);

    internal sealed record PlanEntry(
        [property: JsonPropertyName("kind")] string Kind,
        [property: JsonPropertyName("target")] string Target,
        [property: JsonPropertyName("source")] string Source);
}

[JsonSerializable(typeof(V3Resolver.V3Plan))]
internal partial class V3PlanJsonContext : JsonSerializerContext
{
}
