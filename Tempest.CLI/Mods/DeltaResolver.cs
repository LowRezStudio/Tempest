using System.Collections.Concurrent;
using System.Diagnostics;
using System.Globalization;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace Tempest.CLI.Mods;

/// <summary>
/// Game files that mods change through deltas (<c>deltas/&lt;game path&gt;.tdelta</c> package
/// entries: the objects or rows a mod added, changed or removed, see
/// <c>Tempest.UnrealScript/crates/tempest-assets/src/delta.rs</c>) are derived: the pristine
/// file (or the copy of the one mod that replaces it whole), with every enabled mod's delta
/// applied on top in install order, by the <c>upk</c> sidecar. The resolver rebuilds a file
/// whenever that stack changed (install, remove, enable, disable) and at launch, and restores
/// the backup when no mod contributes to it any more. <c>.tempest/v2/deltas.json</c> remembers
/// what each file was built from so an unchanged stack costs a size and write-time check.
/// </summary>
internal static class DeltaResolver
{
    private const string Prefix = "deltas/";
    private const string Suffix = ".tdelta";

    internal static HashSet<string> AffectedFiles(IEnumerable<ModRecord> mods, IEnumerable<ModRecord> changedMods)
    {
        var changed = changedMods.ToList();
        var targets = changed.SelectMany(m => m.DeltaFiles).Select(Path.GetFullPath).ToHashSet(StringComparer.OrdinalIgnoreCase);
        var deltaManaged = mods.Where(m => m.Enabled).SelectMany(m => m.DeltaFiles).Select(Path.GetFullPath).ToHashSet(StringComparer.OrdinalIgnoreCase);
        // A whole-file mod can replace the base of another mod's deltas.
        targets.UnionWith(changed.SelectMany(m => m.OwnedFiles).Select(Path.GetFullPath).Where(deltaManaged.Contains));
        return targets;
    }

    /// <summary>The game-relative path a <c>deltas/…</c> package entry applies to, or null when the entry is not one.</summary>
    public static string? TargetOf(string entryPath)
    {
        if (!entryPath.StartsWith(Prefix, StringComparison.OrdinalIgnoreCase) || !entryPath.EndsWith(Suffix, StringComparison.OrdinalIgnoreCase)) return null;
        var target = entryPath[Prefix.Length..^Suffix.Length].Replace('\\', '/');
        return target.Length == 0 ? null : target;
    }

    /// <summary>What a delta file touches: object paths of a package delta, <c>table:key</c> of a row delta (lower case). Used for conflicts between mods.</summary>
    public static List<string> Keys(Stream delta)
    {
        using var doc = ReadHeader(delta);
        var root = doc.RootElement;
        var keys = new List<string>();
        if (root.TryGetProperty("ops", out var ops) && ops.ValueKind == JsonValueKind.Array)
        {
            foreach (var op in ops.EnumerateArray())
                if (op.TryGetProperty("path", out var p) && p.ValueKind == JsonValueKind.String) keys.Add(p.GetString()!.ToLowerInvariant());
        }
        if (root.TryGetProperty("tables", out var tables) && tables.ValueKind == JsonValueKind.Array)
        {
            foreach (var table in tables.EnumerateArray())
            {
                var name = table.TryGetProperty("table", out var t) ? t.GetString() ?? "" : "";
                if (!table.TryGetProperty("ops", out var tops) || tops.ValueKind != JsonValueKind.Array) continue;
                foreach (var op in tops.EnumerateArray())
                    if (op.TryGetProperty("key", out var k)) keys.Add($"{name}:{k}".ToLowerInvariant());
            }
        }
        if (root.TryGetProperty("header", out var header) && header.ValueKind == JsonValueKind.Object)
        {
            foreach (var field in header.EnumerateObject()) keys.Add($"header:{field.Name}".ToLowerInvariant());
        }
        return keys;
    }

    /// <summary>
    /// The objects that really conflict when <paramref name="newDelta"/> is applied over <paramref name="installedDelta"/>
    /// on the package <paramref name="relative"/> (lower-case object paths): <c>upk delta check</c> applies both over the
    /// pristine file, merging SWF movies and <c>ObjectReferencer</c> (<c>RefPackageReferencer</c>) arrays and composing
    /// changes to different properties of one object. Null when it cannot tell; the caller then treats every shared object as a conflict.
    /// </summary>
    public static async Task<HashSet<string>?> ConflictsAsync(string resolvedGame, string relative, string installedDelta, string newDelta)
    {
        var gameFile = Path.GetFullPath(Path.Combine(resolvedGame, relative));
        var backup = GamePath.Resolve(Path.Combine(resolvedGame, ".tempest", "v2", "backup"), relative);
        // The game file is pristine until a delta first touches it (the backup is made then).
        var basePath = File.Exists(backup) ? backup : gameFile;
        if (!File.Exists(basePath)) return null;
        try
        {
            var psi = new ProcessStartInfo(FindUpk()) { RedirectStandardError = true, RedirectStandardOutput = true, UseShellExecute = false, CreateNoWindow = true };
            foreach (var a in new[] { "delta", "check", basePath, installedDelta, newDelta, "-I", Path.GetDirectoryName(gameFile)! }) psi.ArgumentList.Add(a);
            using var process = Process.Start(psi) ?? throw new Exception("could not start upk");
            var stderr = process.StandardError.ReadToEndAsync();
            var stdout = await process.StandardOutput.ReadToEndAsync();
            await process.WaitForExitAsync();
            await stderr;
            if (process.ExitCode != 0) return null;
            using var doc = JsonDocument.Parse(stdout.Trim().Split('\n')[^1]);
            var paths = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            // Conflicts, and warnings about objects (one mod deletes what the other changes): `path: what`.
            foreach (var list in new[] { "conflicts", "warnings" })
            {
                foreach (var item in doc.RootElement.GetProperty(list).EnumerateArray())
                {
                    var text = item.GetString() ?? "";
                    var colon = text.IndexOf(": ", StringComparison.Ordinal);
                    if (colon > 0) paths.Add(text[..colon].ToLowerInvariant());
                }
            }
            return paths;
        }
        catch
        {
            return null;
        }
    }

    /// <summary>Does the delta add script classes? Those packages are rebuilt first, so the others decode against the new classes.</summary>
    private static bool AddsClasses(string deltaFile)
    {
        try
        {
            using var stream = File.OpenRead(deltaFile);
            using var doc = ReadHeader(stream);
            if (!doc.RootElement.TryGetProperty("ops", out var ops) || ops.ValueKind != JsonValueKind.Array) return false;
            foreach (var op in ops.EnumerateArray())
            {
                if (op.TryGetProperty("op", out var o) && o.GetString() == "add" && op.TryGetProperty("class", out var c) && string.Equals(c.GetString(), "Class", StringComparison.OrdinalIgnoreCase))
                    return true;
            }
            return false;
        }
        catch
        {
            return false;
        }
    }

    /// <summary>The JSON header of a <c>.tdelta</c>: <c>TDLT</c>, u32 version, u32 length, JSON.</summary>
    private static JsonDocument ReadHeader(Stream delta)
    {
        var fixedPart = new byte[12];
        delta.ReadExactly(fixedPart);
        if (fixedPart[0] != (byte)'T' || fixedPart[1] != (byte)'D' || fixedPart[2] != (byte)'L' || fixedPart[3] != (byte)'T')
            throw new Exception("not a Tempest delta (bad magic)");
        var version = BitConverter.ToUInt32(fixedPart, 4);
        // 1: self-contained; 2: may use shared object files (`shared/<hash>.tobj` in the mod folder);
        // 3: property patches compressed against the base object (applied by `upk`, same header).
        if (version is < 1 or > 4) throw new Exception($"delta version {version} is not supported by this Tempest");
        var length = BitConverter.ToInt32(fixedPart, 8);
        if (length < 2 || length > 256 * 1024 * 1024) throw new Exception("delta header length out of range");
        var json = new byte[length];
        delta.ReadExactly(json);
        return JsonDocument.Parse(json);
    }

    // ----- the upk sidecar ----------------------------------------------------------------

    /// <summary>
    /// The <c>upk</c> binary: <c>TEMPEST_UPK</c>, next to this executable (the launcher bundles it with
    /// tempest), or the development build in the repository.
    /// </summary>
    public static string FindUpk()
    {
        var name = OperatingSystem.IsWindows() ? "upk.exe" : "upk";
        if (Environment.GetEnvironmentVariable("TEMPEST_UPK") is { Length: > 0 } env && File.Exists(env)) return env;
        var beside = Path.Combine(AppContext.BaseDirectory, name);
        if (File.Exists(beside)) return beside;
        for (var dir = new DirectoryInfo(AppContext.BaseDirectory); dir != null; dir = dir.Parent)
        {
            foreach (var profile in (ReadOnlySpan<string>)["release", "debug"])
            {
                var dev = Path.Combine(dir.FullName, "Tempest.UnrealScript", "target", profile, name);
                if (File.Exists(dev)) return dev;
            }
        }
        throw new Exception("the upk tool that applies mod deltas is not installed next to tempest (set TEMPEST_UPK to its path)");
    }

    /// <summary>
    /// Rebuilds every file of <paramref name="jobs"/> in one <c>upk delta batch</c> run, so the
    /// class database is loaded once, and moves the outputs over the game files once it exited.
    /// </summary>
    private static async Task RebuildAsync(List<Job> jobs, Dictionary<string, ResolvedFile> state, Report report, Action<double, string>? progress)
    {
        var plan = Path.Combine(Path.GetTempPath(), $"tempest-deltas-{Environment.ProcessId}.json");
        using (var stream = File.Create(plan))
        using (var json = new Utf8JsonWriter(stream))
        {
            json.WriteStartObject();
            // How hard upk may push the machine: files rebuilt side by side, and decoded shared
            // objects waiting for their turn. A big map needs a few GB per file rebuilt.
            var ram = GC.GetGCMemoryInfo().TotalAvailableMemoryBytes;
            const long GiB = 1L << 30;
            json.WriteNumber("parallel", ram >= 24 * GiB ? 2 : 1);
            json.WriteNumber("sharedBudget", ram >= 24 * GiB ? 4 * GiB : ram >= 12 * GiB ? 2 * GiB : 1 * GiB);
            json.WriteStartArray("jobs");
            foreach (var job in jobs)
            {
                json.WriteStartObject();
                json.WriteString("base", job.BasePath);
                json.WriteStartArray("deltas");
                foreach (var c in job.Stack) json.WriteStringValue(c.DeltaFile);
                json.WriteEndArray();
                json.WriteString("out", job.Tmp);
                // Script packages, or a marshal's token tables, come from the game file's folder (the backup folder has none).
                json.WriteString("dir", Path.GetDirectoryName(job.GameFile));
                json.WriteString("game", job.GameFile);
                json.WriteEndObject();
            }
            json.WriteEndArray();
            json.WriteEndObject();
        }

        var results = new string?[jobs.Count];
        string stderr;
        int code;
        try
        {
            var psi = new ProcessStartInfo(FindUpk()) { RedirectStandardError = true, RedirectStandardOutput = true, UseShellExecute = false, CreateNoWindow = true };
            foreach (var a in new[] { "delta", "batch", plan }) psi.ArgumentList.Add(a);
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
                    var i = e.TryGetProperty("job", out var j) && j.TryGetInt32(out var n) ? n : -1;
                    var job = i >= 0 && i < jobs.Count ? jobs[i] : null;
                    var text = (string name) => e.TryGetProperty(name, out var v) ? v.GetString() ?? "" : "";
                    switch (text("event"))
                    {
                        case "progress":
                            progress?.Invoke(e.GetProperty("fraction").GetDouble(), Describe(text("stage"), job, i, jobs.Count));
                            break;
                        case "warning" when job != null:
                            report.Warnings.Add($"{job.Relative}: {text("text")}");
                            break;
                        case "drift" when job != null:
                            report.Drift.Add($"{job.Relative}: {text("text")} was changed since the delta was made; the delta's version won");
                            break;
                        case "done" when job != null:
                            results[i] = "";
                            break;
                        case "error" when job != null:
                            results[i] = text("message");
                            break;
                    }
                }
            }
            await process.WaitForExitAsync();
            stderr = await stderrTask;
            code = process.ExitCode;
        }
        catch (Exception ex)
        {
            stderr = $"error: {ex.Message}";
            code = -1;
        }
        finally
        {
            try { File.Delete(plan); } catch { }
        }

        for (var i = 0; i < jobs.Count; i++)
        {
            var job = jobs[i];
            try
            {
                if (results[i] is { Length: > 0 } message) throw new Exception(message);
                if (results[i] == null || !File.Exists(job.Tmp))
                    throw new Exception(stderr.Split('\n').LastOrDefault(l => l.Contains("error", StringComparison.OrdinalIgnoreCase))?.Trim() ?? $"upk exited {code}");
                Directory.CreateDirectory(Path.GetDirectoryName(job.GameFile)!);
                File.Move(job.Tmp, job.GameFile, overwrite: true);
                var output = Stamp(job.GameFile);
                job.Stamps[job.GameFile] = output;
                state[job.Relative] = new ResolvedFile { Stack = job.StackHash, Output = output.Hash, Stamps = job.Stamps };
                report.Rebuilt.Add(job.Relative);
            }
            catch (Exception ex)
            {
                try { if (File.Exists(job.Tmp)) File.Delete(job.Tmp); } catch { }
                report.Errors.Add($"{job.Relative}: could not apply the deltas of {string.Join(", ", job.Stack.Select(c => $"'{c.Mod.Name}'"))}: {ex.Message}");
            }
        }
    }

    private static string Describe(string stage, Job? job, int index, int count)
    {
        var file = job == null ? "" : $"{Path.GetFileName(job.Relative)} ({index + 1}/{count})";
        return stage switch
        {
            "classes" => "Loading the game's classes",
            "open" => $"Reading {file}",
            "apply" => $"Applying changes to {file}",
            "save" => $"Writing {file}",
            _ => "Done",
        };
    }

    // ----- state ----------------------------------------------------------------------------

    public sealed class ResolvedFile
    {
        /// <summary>Hash of what the file was built from: base identity and every delta, in order.</summary>
        public string Stack { get; set; } = "";
        /// <summary>SHA-256 of the file as written.</summary>
        public string Output { get; set; } = "";
        /// <summary>Hashes of the base, the deltas and the output by full path, valid while size and write time match.</summary>
        public Dictionary<string, FileStamp> Stamps { get; set; } = [];
    }

    public sealed class FileStamp
    {
        public long Length { get; set; }
        public long Modified { get; set; }
        public string Hash { get; set; } = "";
    }

    internal static string StatePath(string resolvedGame) => Path.Combine(resolvedGame, ".tempest", "v2", "deltas.json");

    internal static Dictionary<string, ResolvedFile> LoadState(string resolvedGame)
    {
        try
        {
            var path = StatePath(resolvedGame);
            if (!File.Exists(path)) return new Dictionary<string, ResolvedFile>(StringComparer.OrdinalIgnoreCase);
            var stored = JsonSerializer.Deserialize(File.ReadAllText(path), DeltaJsonContext.Default.DictionaryStringResolvedFile) ?? [];
            // Keys recorded before paths were canonicalised may spell the file differently than
            // the game folder does; one entry per file, under the name on disk.
            var state = new Dictionary<string, ResolvedFile>(StringComparer.OrdinalIgnoreCase);
            foreach (var (relative, file) in stored)
            {
                try
                {
                    state[GamePath.Canonical(resolvedGame, relative)] = file;
                }
                catch
                {
                    state[relative] = file;
                }
            }
            return state;
        }
        catch (Exception ex)
        {
            throw new IOException($"Could not read delta state: {ex.Message}", ex);
        }
    }

    internal static void SaveState(string resolvedGame, Dictionary<string, ResolvedFile> state)
    {
        var path = StatePath(resolvedGame);
        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        ModCommands.WriteAtomic(path, JsonSerializer.Serialize(state, DeltaJsonContext.Default.DictionaryStringResolvedFile));
    }

    public sealed class Report
    {
        public List<string> Rebuilt { get; } = [];
        public List<string> Restored { get; } = [];
        /// <summary>Objects or rows a delta replaced that another mod (or a game update) had changed first; the later mod won.</summary>
        public List<string> Drift { get; } = [];
        public List<string> Warnings { get; } = [];
        public List<string> Errors { get; } = [];
    }

    private sealed record Contribution(ModRecord Mod, string DeltaFile);

    // ----- the shared backup ----------------------------------------------------------------
    //
    // <c>.tempest/v2/backup/&lt;path&gt;</c> is the game's own copy of a file, made when a mod first
    // touches it, whether it replaces the whole file or patches it with a delta. It stays while
    // any installed V2 mod still needs it: one that owns the file (enabled or not, a disabled one
    // is put back from its snapshot over it) or an enabled one patching it.

    /// <summary>Whether a V2 mod other than <paramref name="except"/> replaces the whole of <paramref name="relative"/>, enabled or not.</summary>
    private static bool OwnedByAnother(string resolvedGame, IEnumerable<ModRecord> mods, string relative, ModRecord? except = null) =>
        mods.Any(m => !ReferenceEquals(m, except) && (except == null || !string.Equals(m.Id, except.Id, StringComparison.OrdinalIgnoreCase)) &&
            string.Equals(m.Kind, "V2", StringComparison.OrdinalIgnoreCase) &&
            m.OwnedFiles.Any(f => string.Equals(Relative(resolvedGame, f), relative, StringComparison.OrdinalIgnoreCase)));

    /// <summary>
    /// Whether the backup of <paramref name="gameFile"/> must stay when <paramref name="leaving"/>,
    /// which owns the file, is removed: another mod owns it too, an enabled one patches it, or a
    /// build of it from deltas is still on disk (the resolver takes that one down from the backup).
    /// </summary>
    internal static bool BackupStillNeeded(string gamePath, string resolvedGame, string gameFile, ModRecord leaving)
    {
        var relative = Relative(resolvedGame, gameFile);
        if (LoadState(resolvedGame).ContainsKey(relative)) return true;
        if (!File.Exists(ModCommands.GetMetadataPath(gamePath))) return false;
        var others = ModCommands.LoadMetadata(gamePath).Where(m => !string.Equals(m.Id, leaving.Id, StringComparison.OrdinalIgnoreCase)).ToList();
        return OwnedByAnother(resolvedGame, others, relative) ||
            others.Any(m => m.Enabled && m.DeltaFiles.Any(f => string.Equals(Relative(resolvedGame, f), relative, StringComparison.OrdinalIgnoreCase)));
    }

    /// <summary>Whether <paramref name="gameFile"/> is what the resolver last built there from deltas.</summary>
    internal static bool IsBuilt(string resolvedGame, string gameFile)
    {
        try
        {
            return File.Exists(gameFile) && LoadState(resolvedGame).TryGetValue(Relative(resolvedGame, gameFile), out var built) && HashFile(gameFile) == built.Output;
        }
        catch
        {
            return false;
        }
    }

    /// <summary>Whether two files hold the same bytes.</summary>
    internal static bool SameContent(string a, string b)
    {
        try
        {
            return File.Exists(a) && File.Exists(b) && new FileInfo(a).Length == new FileInfo(b).Length && HashFile(a) == HashFile(b);
        }
        catch
        {
            return false;
        }
    }

    private static string OwnerSnapshot(string resolvedGame, ModRecord owner, string relative) =>
        string.Equals(owner.Kind, "V2", StringComparison.OrdinalIgnoreCase)
            ? GamePath.Resolve(TempestPathUtility.GetLocalV2ModDirectory(resolvedGame, owner.Id), $"files/{relative}")
            : Path.Combine(TempestPathUtility.GetLocalV1ModDirectory(resolvedGame, owner.Id), "files", Path.GetFileName(relative));

    /// <summary>A file whose stack changed since it was last built.</summary>
    private sealed record Job(string Relative, string GameFile, string BasePath, List<Contribution> Stack, string StackHash, Dictionary<string, FileStamp> Stamps)
    {
        public string Tmp => GameFile + ".tempest-resolving";
    }

    // ----- resolving --------------------------------------------------------------------------

    /// <summary>
    /// Bring every delta-managed game file up to date with the enabled mods. Call under the
    /// mod lock, after mods.json was saved. Never throws: problems are reported.
    /// <paramref name="progress"/> hears the fraction done and what is being worked on while
    /// files are rebuilt (nothing when every file is up to date).
    /// </summary>
    public static async Task<Report> ResolveAsync(string gamePath, Action<double, string>? progress = null, IReadOnlyCollection<string>? targets = null, IReadOnlyList<ModRecord>? installedMods = null)
    {
        var report = new Report();
        if (targets is { Count: 0 }) return report;
        try
        {
            var resolvedGame = GameFolderResolver.Resolve(gamePath);
            var selected = targets?.Select(f => Relative(resolvedGame, f)).ToHashSet(StringComparer.OrdinalIgnoreCase);
            var state = LoadState(resolvedGame);
            var mods = installedMods ?? (File.Exists(ModCommands.GetMetadataPath(gamePath)) ? ModCommands.LoadMetadata(gamePath) : []);
            var v2 = mods.Where(m => string.Equals(m.Kind, "V2", StringComparison.OrdinalIgnoreCase)).ToList();

            // Who contributes what, in install order.
            var contributions = new Dictionary<string, List<Contribution>>(StringComparer.OrdinalIgnoreCase);
            foreach (var mod in v2.Where(m => m.Enabled).OrderBy(m => m.InstalledAt ?? DateTime.MinValue).ThenBy(m => m.Id, StringComparer.OrdinalIgnoreCase))
            {
                var modDir = TempestPathUtility.GetLocalV2ModDirectory(resolvedGame, mod.Id);
                foreach (var file in mod.DeltaFiles)
                {
                    var relative = Relative(resolvedGame, file);
                    if (selected != null && !selected.Contains(relative)) continue;
                    // Never build (or restore) a file outside the game folder.
                    if (GamePath.IsOutside(relative))
                    {
                        report.Errors.Add($"'{mod.Name}': its delta target '{file}' is not inside the game folder '{resolvedGame}'; reinstall the mod");
                        continue;
                    }
                    // The mod folder keeps the spelling the package shipped; an install made on a
                    // case-insensitive disk may not match the game's (see GamePath).
                    var deltaFile = GamePath.Resolve(modDir, $"deltas/{relative}{Suffix}");
                    if (!File.Exists(deltaFile))
                    {
                        report.Errors.Add($"'{mod.Name}': its delta for {relative} is missing from the mod folder");
                        continue;
                    }
                    if (!contributions.TryGetValue(relative, out var list)) contributions[relative] = list = [];
                    list.Add(new Contribution(mod, deltaFile));
                }
            }
            // Whole-file owners: their copy is the base the deltas go on.
            var owners = new Dictionary<string, ModRecord>(StringComparer.OrdinalIgnoreCase);
            foreach (var mod in mods.Where(m => m.Enabled))
            {
                foreach (var file in mod.OwnedFiles) owners[Relative(resolvedGame, file)] = mod;
            }

            var files = new HashSet<string>(contributions.Keys, StringComparer.OrdinalIgnoreCase);
            files.UnionWith(state.Keys);
            if (selected != null) files.IntersectWith(selected);
            if (report.Errors.Count > 0) return report;
            if (files.Count == 0) return report;

            // Script packages gaining classes first: the class database the other
            // packages decode against is read from disk.
            var ordered = files
                .OrderByDescending(f => contributions.TryGetValue(f, out var c) && c.Any(x => AddsClasses(x.DeltaFile)))
                .ThenBy(f => f, StringComparer.OrdinalIgnoreCase)
                .ToList();

            // Files without a matching stamp (first launch, after a game update) add up to
            // gigabytes, so they are hashed in parallel before the ordered pass below.
            var unstamped = new List<string>();
            foreach (var relative in ordered)
            {
                if (!contributions.TryGetValue(relative, out var stack) || stack.Count == 0) continue;
                state.TryGetValue(relative, out var previous);
                var basePath = owners.TryGetValue(relative, out var owner)
                    ? OwnerSnapshot(resolvedGame, owner, relative)
                    : GamePath.Resolve(Path.Combine(resolvedGame, ".tempest", "v2", "backup"), relative);
                var inputs = stack.Select(c => c.DeltaFile).Append(basePath).Append(Path.GetFullPath(Path.Combine(resolvedGame, relative)));
                unstamped.AddRange(inputs.Where(path => File.Exists(path) && Recorded(path, previous?.Stamps) == null));
            }
            var fresh = new ConcurrentDictionary<string, FileStamp>(StringComparer.OrdinalIgnoreCase);
            Parallel.ForEach(unstamped.Distinct(StringComparer.OrdinalIgnoreCase), path => fresh[path] = Stamp(path));

            var changed = false;
            var jobs = new List<Job>();
            foreach (var relative in ordered)
            {
                var gameFile = Path.GetFullPath(Path.Combine(resolvedGame, relative));
                var backup = GamePath.Resolve(Path.Combine(resolvedGame, ".tempest", "v2", "backup"), relative);
                contributions.TryGetValue(relative, out var stack);
                owners.TryGetValue(relative, out var owner);
                state.TryGetValue(relative, out var previous);
                var stamps = new Dictionary<string, FileStamp>(StringComparer.OrdinalIgnoreCase);
                var rehashed = false;
                string Hash(string path)
                {
                    var stamp = Stamp(path, previous?.Stamps, fresh);
                    if (!ReferenceEquals(stamp, previous?.Stamps.GetValueOrDefault(path))) rehashed = true;
                    stamps[path] = stamp;
                    return stamp.Hash;
                }

                if (stack == null || stack.Count == 0)
                {
                    // No delta touches it any more: back to the base.
                    if (state.ContainsKey(relative))
                    {
                        var original = owner != null
                            ? OwnerSnapshot(resolvedGame, owner, relative)
                            : backup;
                        if (!File.Exists(original))
                        {
                            // Nothing to put back when the file on disk is no longer our build
                            // (the game's file was restored over it): the record just goes.
                            if (owner == null && File.Exists(gameFile) && Hash(gameFile) != state[relative].Output)
                            {
                                state.Remove(relative);
                                changed = true;
                                continue;
                            }
                            report.Errors.Add($"{relative}: the base file is missing; cannot remove the last delta");
                            continue;
                        }
                        // The owner's own copy is the whole file again; without one, the game's.
                        File.Copy(original, gameFile, overwrite: true);
                        // A disabled mod that replaces the file still needs the backup: it is
                        // what its removal puts back.
                        if (owner == null && !OwnedByAnother(resolvedGame, mods, relative)) File.Delete(backup);
                        state.Remove(relative);
                        changed = true;
                        report.Restored.Add(relative);
                    }
                    continue;
                }

                // The base: the owner's copy, else the pristine file (kept as the backup
                // from the moment a delta first touches it, like a whole-file install does).
                string basePath;
                string baseId;
                if (owner != null)
                {
                    basePath = OwnerSnapshot(resolvedGame, owner, relative);
                    baseId = $"mod:{owner.Id}@{owner.Version}:{Hash(basePath)}";
                    if (!File.Exists(backup) && !state.ContainsKey(relative) &&
                        !string.Equals(owner.Kind, "V2", StringComparison.OrdinalIgnoreCase))
                    {
                        var legacyBackup = TempestPathUtility.GetLocalV1BackupPath(resolvedGame, Path.GetFileName(relative));
                        if (File.Exists(legacyBackup))
                        {
                            Directory.CreateDirectory(Path.GetDirectoryName(backup)!);
                            File.Copy(legacyBackup, backup);
                        }
                    }
                }
                else
                {
                    if (!File.Exists(backup))
                    {
                        if (!File.Exists(gameFile))
                        {
                            report.Errors.Add($"{relative}: the game has no such file, the deltas of {string.Join(", ", stack.Select(c => $"'{c.Mod.Name}'"))} cannot be applied");
                            continue;
                        }
                        // The file on disk is the base unless it is our own build of it (the game
                        // put its file back, or an older version moved the backup there).
                        if (previous != null && Hash(gameFile) == previous.Output)
                        {
                            report.Errors.Add($"{relative}: the original backup is missing; refusing to use the patched game file as its own base");
                            continue;
                        }
                        Directory.CreateDirectory(Path.GetDirectoryName(backup)!);
                        File.Copy(gameFile, backup);
                    }
                    basePath = backup;
                    baseId = $"pristine:{Hash(backup)}";
                }

                var stackHash = StackHash(baseId, stack, Hash);
                if (previous != null && previous.Stack == stackHash && File.Exists(gameFile) && Hash(gameFile) == previous.Output)
                {
                    if (rehashed)
                    {
                        previous.Stamps = stamps;
                        changed = true;
                    }
                    continue;
                }
                stamps.Remove(gameFile);
                jobs.Add(new Job(relative, gameFile, basePath, stack, stackHash, stamps));
            }
            if (jobs.Count > 0)
            {
                await RebuildAsync(jobs, state, report, progress);
                changed = true;
            }
            if (changed) SaveState(resolvedGame, state);
        }
        catch (Exception ex)
        {
            report.Errors.Add($"could not resolve mod deltas: {ex.Message}");
        }
        return report;
    }

    /// <summary>
    /// Runs the resolver and prints what it did on stderr (JSON outputs on stdout stay clean),
    /// with <c>[progress] 42% what</c> lines while it rebuilds files (the launcher's progress bar).
    /// </summary>
    public static async Task ResolveAndReportAsync(string gamePath, IReadOnlyCollection<string>? targets = null, bool requireSuccess = false, IReadOnlyList<ModRecord>? installedMods = null)
    {
        var report = await ResolveAsync(gamePath, (fraction, what) => Console.Error.WriteLine(string.Create(CultureInfo.InvariantCulture, $"[progress] {Math.Floor(fraction * 100)}% {what}")), targets, installedMods);
        foreach (var f in report.Rebuilt) await Console.Error.WriteLineAsync($"[deltas] rebuilt {f}");
        foreach (var f in report.Restored) await Console.Error.WriteLineAsync($"[deltas] restored {f}");
        foreach (var d in report.Drift) await Console.Error.WriteLineAsync($"[deltas] note: {d}");
        foreach (var w in report.Warnings) await Console.Error.WriteLineAsync($"Warning: {w}");
        foreach (var e in report.Errors) await Console.Error.WriteLineAsync($"Error: {e}");
        if (requireSuccess && report.Errors.Count > 0)
            throw new IOException(string.Join(Environment.NewLine, report.Errors));
    }

    /// <summary>
    /// Bump when upk's output changes for the same inputs, so files built by an older
    /// upk are rebuilt once. 2: upk no longer writes an empty compressed chunk (it
    /// corrupted the heap on Windows with GameUI_SF deltas, e.g. Facet).
    /// </summary>
    private const int BuilderVersion = 2;

    internal static string StackHashFromHashes(string baseId, IEnumerable<(ModRecord Mod, string DeltaHash)> stack)
    {
        var sb = new StringBuilder($"builder:{BuilderVersion}\n").Append(baseId);
        foreach (var (mod, deltaHash) in stack)
            sb.Append('\n').Append(mod.Id).Append('@').Append(mod.Version).Append(':').Append(deltaHash);
        return Convert.ToHexStringLower(SHA256.HashData(Encoding.UTF8.GetBytes(sb.ToString())));
    }

    private static string StackHash(string baseId, List<Contribution> stack, Func<string, string> hash) =>
        StackHashFromHashes(baseId, stack.Select(c => (c.Mod, hash(c.DeltaFile))));

    /// <summary>
    /// The recorded hash while the file keeps its size and write time, else a fresh one: hashing
    /// every delta-managed package at each launch took seconds before the game could start.
    /// </summary>
    private static FileStamp Stamp(string path, params IReadOnlyDictionary<string, FileStamp>?[] known)
    {
        foreach (var stamps in known)
        {
            if (Recorded(path, stamps) is { } stamp) return stamp;
        }
        var info = new FileInfo(path);
        return new FileStamp { Length = info.Length, Modified = info.LastWriteTimeUtc.Ticks, Hash = HashFile(path) };
    }

    /// <summary>The stamp <paramref name="known"/> has for the file, while its size and write time still match.</summary>
    internal static FileStamp? Recorded(string path, IReadOnlyDictionary<string, FileStamp>? known)
    {
        if (known == null || !known.TryGetValue(path, out var stamp)) return null;
        var info = new FileInfo(path);
        return info.Length == stamp.Length && info.LastWriteTimeUtc.Ticks == stamp.Modified ? stamp : null;
    }

    private static string HashFile(string path)
    {
        using var stream = File.OpenRead(path);
        return Convert.ToHexStringLower(SHA256.HashData(stream));
    }

    private static string Relative(string resolvedGame, string file)
    {
        var relative = Path.IsPathRooted(file) ? Path.GetRelativePath(resolvedGame, file) : file;
        return relative.Replace('\\', '/');
    }
}

[JsonSerializable(typeof(Dictionary<string, DeltaResolver.ResolvedFile>))]
internal partial class DeltaJsonContext : JsonSerializerContext
{
}
