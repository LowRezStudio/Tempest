using System.IO.Compression;
using System.Text.Json;
using System.Text.Json.Serialization;
using Tempest.CLI.Launcher;
using Tempest.CLI.Mods;

namespace Tempest.CLI.Server;

/// <summary>What <c>server build-mods</c> prints and leaves in <see cref="ServerModBuild.ReportName"/>.</summary>
public sealed class ServerModReport
{
    public bool Success { get; set; }
    public string Message { get; set; } = "";
    /// <summary>The id of the mod that failed, when one did.</summary>
    public string? FailedMod { get; set; }
    public List<ServerModEntry> Mods { get; set; } = [];
    /// <summary>The packages the mods bring or change, as the server gets them.</summary>
    public List<ServerModFile> Files { get; set; } = [];
}

public sealed class ServerModFile
{
    /// <summary>Relative to the server folder.</summary>
    public string Path { get; set; } = "";
    /// <summary>Its size as a client has it.</summary>
    public long ClientBytes { get; set; }
    /// <summary>Its size on the server: smaller when it was stripped.</summary>
    public long Bytes { get; set; }
}

public sealed class ServerModEntry
{
    public string Id { get; set; } = "";
    public string Name { get; set; } = "";
    public string Version { get; set; } = "";
    /// <summary>DLLs to load into the game server, relative to the server folder, in this order.</summary>
    public List<string> Dlls { get; set; } = [];
    /// <summary>Game files the mod changes that only a client loads.</summary>
    public List<string> LeftOut { get; set; } = [];
    /// <summary>Game files the mod changes that are not there to change; <c>server check-mods</c> only.</summary>
    public List<string> Missing { get; set; } = [];
    /// <summary>Mods it needs beside it; <c>server check-mods</c> only, a build without them fails.</summary>
    public List<string> Needs { get; set; } = [];
}

[JsonSourceGenerationOptions(PropertyNamingPolicy = JsonKnownNamingPolicy.CamelCase, WriteIndented = false)]
[JsonSerializable(typeof(ServerModReport))]
internal partial class ServerModJsonContext : JsonSerializerContext;

/// <summary>
/// Makes a copy of a server folder with mods installed. The source is never written to, so matches
/// that run from it, or from an earlier copy, are not disturbed.
/// </summary>
internal static class ServerModBuild
{
    /// <summary>Written last: a folder without it is an unfinished build.</summary>
    public const string ReportName = "server-mods.json";

    /// <summary>Smaller files are copied: settings and the like, which the game may write to.</summary>
    private const long LinkFrom = 64 * 1024;

    private const string StripFolder = "strip";

    public static async Task<ServerModReport> RunAsync(string source, string target, IReadOnlyList<string> packages, CancellationToken cancellationToken)
    {
        var report = new ServerModReport();
        try
        {
            var ordered = Order(packages.Select(Read).ToList());
            Console.Error.WriteLine("== files");
            CopyTree(source, target, cancellationToken);

            // A stripped server folder needs what the mods bring to be stripped as well.
            var stripped = Directory.Exists(Path.Combine(source, "ChaosGame", ServerStrip.ServerCookedDir))
                || File.Exists(Path.Combine(source, "server-report.json"));
            if (!await InstallAsync(report, target, ordered, stripped, check: false, cancellationToken)) return report;

            DeleteLeftovers(target, report.Mods);
            report.Success = true;
            report.Message = $"{report.Mods.Count} mod(s) installed";
            await File.WriteAllTextAsync(Path.Combine(target, ReportName), Serialize(report), cancellationToken);
            return report;
        }
        catch (Exception exception) when (exception is not OperationCanceledException)
        {
            return Fail(report, exception.Message);
        }
    }

    /// <summary>
    /// What a stripped server would make of the mods, without one: installs them the same way in
    /// <paramref name="target"/>, an empty scratch folder that gets only the files of the game
    /// folder <paramref name="game"/> they change.
    /// </summary>
    public static async Task<ServerModReport> CheckAsync(string game, string target, IReadOnlyList<string> packages, CancellationToken cancellationToken)
    {
        var report = new ServerModReport();
        try
        {
            var ordered = Order(packages.Select(Read).ToList());
            Console.Error.WriteLine("== files");
            Gather(game, target, ordered, cancellationToken);
            if (!await InstallAsync(report, target, ordered, stripped: true, check: true, cancellationToken)) return report;

            report.Success = true;
            report.Message = "a server can install it";
            return report;
        }
        catch (Exception exception) when (exception is not OperationCanceledException)
        {
            return Fail(report, exception.Message);
        }
    }

    /// <summary>Installs the mods in a server folder and strips what they change; false when one fails.</summary>
    private static async Task<bool> InstallAsync(ServerModReport report, string target, List<Package> ordered, bool stripped, bool check, CancellationToken cancellationToken)
    {
        var architecture = ServerContent.ArchitectureOfInstall(target);
        var changed = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        using (var modLock = await ModLock.AcquireAsync(target))
        {
            foreach (var package in ordered)
            {
                cancellationToken.ThrowIfCancellationRequested();
                report.FailedMod = package.Manifest.Id;
                Console.Error.WriteLine($"== {package.Manifest.Id} {package.Manifest.Version}");
                foreach (var file in package.GameFiles)
                {
                    var path = Path.GetFullPath(Path.Combine(target, GamePath.Canonical(target, file)));
                    if (File.Exists(path)) HardLink.Detach(path);
                }
                var installer = new ModV2Installer
                {
                    KeepsGameFile = stripped ? file => ServerContent.Keeps(file, architecture) && !IsMissingBase(target, package, file) : null,
                };
                // Another mod of the set may bring the file this one changes.
                var missing = check ? package.Deltas.Where(file => ServerContent.Keeps(file, architecture) && IsMissingBase(target, package, file)).ToList() : [];
                var result = await ModCommands.InstallOneAsync(target, package.File, replace: false, allowUntrusted: false,
                    ignoreTempestVersion: false, modLock, installer: installer);
                if (!result.Success || result.Mod == null)
                {
                    Fail(report, result.Message);
                    return false;
                }
                var needs = result.MissingDependencies?.Select(needed => needed.ToString()).ToList() ?? [];
                if (needs.Count > 0 && !check)
                {
                    Fail(report, $"'{result.Mod.Name}' needs {string.Join(", ", needs)}, which is not among the server's mods.");
                    return false;
                }

                changed.UnionWith(result.Mod.OwnedFiles);
                changed.UnionWith(result.Mod.DeltaFiles);
                var dllFolder = Path.Combine(TempestPathUtility.GetLocalV2ModDirectory(target, result.Mod.Id), "dlls");
                report.Mods.Add(new ServerModEntry
                {
                    Id = result.Mod.Id,
                    Name = result.Mod.Name,
                    Version = result.Mod.Version,
                    Dlls = ModDlls.ForProcess(dllFolder, architecture == BinaryArchitecture.Win64)
                        .Select(dll => Path.GetRelativePath(target, dll).Replace('\\', '/'))
                        .Order(StringComparer.OrdinalIgnoreCase).ToList(),
                    LeftOut = installer.LeftOut.Except(missing, StringComparer.OrdinalIgnoreCase).ToList(),
                    Missing = missing,
                    Needs = needs,
                });
            }
        }
        report.FailedMod = null;

        var touched = changed.Where(file => ServerContent.IsPackage(Path.GetRelativePath(target, file)) && File.Exists(file)).ToList();
        var before = touched.ToDictionary(file => file, file => new FileInfo(file).Length);
        if (stripped && touched.Count > 0)
        {
            Console.Error.WriteLine("== packages");
            await StripAsync(target, touched, cancellationToken);
        }
        report.Files = touched.Order(StringComparer.OrdinalIgnoreCase).Select(file => new ServerModFile
        {
            Path = Path.GetRelativePath(target, file).Replace('\\', '/'),
            ClientBytes = before[file],
            Bytes = new FileInfo(file).Length,
        }).ToList();
        return true;
    }

    /// <summary>
    /// The part of a server folder the mods' installation reads: the game's own copy of each file they
    /// change, the executable that says which build it is, and the script packages stripping needs.
    /// </summary>
    private static void Gather(string game, string target, List<Package> packages, CancellationToken cancellationToken)
    {
        var architecture = ServerContent.ArchitectureOfInstall(game);
        var wanted = packages.SelectMany(package => package.GameFiles).Where(file => ServerContent.Keeps(file, architecture)).ToHashSet(StringComparer.OrdinalIgnoreCase);
        wanted.Add($"Binaries/{(architecture == BinaryArchitecture.Win64 ? "Win64" : "Win32")}/Paladins.exe");
        var cookedFolders = wanted.Where(ServerContent.IsPackage).Select(file => Path.GetDirectoryName(file)!).Distinct(StringComparer.OrdinalIgnoreCase).ToList();
        foreach (var folder in cookedFolders)
        {
            var cooked = Path.Combine(game, GamePath.Canonical(game, folder));
            if (!Directory.Exists(cooked)) continue;
            foreach (var file in Directory.EnumerateFiles(cooked, "*.upk").Where(file => ServerContent.IsPreloadedPackage(Path.GetFileName(file))))
                wanted.Add(Path.GetRelativePath(game, file).Replace('\\', '/'));
        }

        foreach (var file in wanted)
        {
            cancellationToken.ThrowIfCancellationRequested();
            var relative = GamePath.Canonical(game, file);
            // With mods installed in the game folder, the launcher keeps the game's own file here.
            var original = Path.Combine(game, ".tempest", "v2", "backup", relative);
            var source = File.Exists(original) ? original : Path.Combine(game, relative);
            if (!File.Exists(source)) continue;
            var copy = Path.Combine(target, relative);
            Directory.CreateDirectory(Path.GetDirectoryName(copy)!);
            // Never linked: this is somebody's game.
            File.Copy(source, copy);
        }
        // What a game folder is told by.
        foreach (var folder in new[] { "Binaries", "Engine", Path.Combine("ChaosGame", "CookedPCConsole") })
            Directory.CreateDirectory(Path.Combine(target, folder));
    }

    public static string Serialize(ServerModReport report) =>
        JsonSerializer.Serialize(report, ServerModJsonContext.Default.ServerModReport);

    private static ServerModReport Fail(ServerModReport report, string message)
    {
        report.Success = false;
        report.Message = message;
        return report;
    }

    private static bool IsMissingBase(string target, Package package, string file) =>
        package.Deltas.Contains(file) && !File.Exists(Path.Combine(target, GamePath.Canonical(target, file)));

    /// <param name="GameFiles">Paths relative to the game folder that installing may write to.</param>
    /// <param name="Deltas">Those of them the package changes rather than brings.</param>
    private sealed record Package(string File, ModManifest Manifest, List<string> GameFiles, HashSet<string> Deltas);

    private static Package Read(string file)
    {
        if (ModFormatDetector.Detect(file) != ModFormatVersion.V2)
            throw new InvalidDataException($"{Path.GetFileName(file)} is not a .tempest package.");
        using var archive = ZipFile.OpenRead(file);
        var entry = archive.GetEntry("manifest.toml")
            ?? throw new InvalidDataException($"{Path.GetFileName(file)} has no manifest.toml.");
        using var reader = new StreamReader(entry.Open());
        var manifest = ModV2Installer.ParseManifest(reader.ReadToEnd());
        if (manifest.Id.Length == 0)
            throw new InvalidDataException($"{Path.GetFileName(file)}: manifest.toml has no mod id.");

        var files = new List<string>();
        var deltas = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var name in archive.Entries.Select(e => e.FullName.Replace('\\', '/')).Where(name => !name.EndsWith('/')))
        {
            if (DeltaResolver.TargetOf(name) is { } changed)
            {
                files.Add(changed);
                deltas.Add(changed);
            }
            else if (name.StartsWith("files/", StringComparison.OrdinalIgnoreCase)) files.Add(name["files/".Length..]);
        }
        return new Package(file, manifest, files, deltas);
    }

    /// <summary>The packages with everything a mod depends on before it, otherwise as given.</summary>
    private static List<Package> Order(List<Package> packages)
    {
        var byId = new Dictionary<string, Package>(StringComparer.OrdinalIgnoreCase);
        foreach (var package in packages)
        {
            if (!byId.TryAdd(package.Manifest.Id, package))
                throw new InvalidDataException($"The mod '{package.Manifest.Id}' is listed twice.");
        }

        var ordered = new List<Package>();
        var visited = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var package in packages) Visit(package);
        return ordered;

        void Visit(Package package)
        {
            if (!visited.Add(package.Manifest.Id)) return;
            foreach (var dependency in package.Manifest.Dependencies)
                if (byId.TryGetValue(dependency.Id, out var needed)) Visit(needed);
            ordered.Add(package);
        }
    }

    private static void CopyTree(string source, string target, CancellationToken cancellationToken)
    {
        foreach (var root in Directory.EnumerateDirectories(source).Where(dir => !Path.GetFileName(dir).StartsWith('.')))
        {
            Directory.CreateDirectory(Path.Combine(target, Path.GetFileName(root)));
            foreach (var directory in Directory.EnumerateDirectories(root, "*", SearchOption.AllDirectories))
                Directory.CreateDirectory(Path.Combine(target, Path.GetRelativePath(source, directory)));
            foreach (var file in Directory.EnumerateFiles(root, "*", SearchOption.AllDirectories))
            {
                cancellationToken.ThrowIfCancellationRequested();
                CopyFile(file, Path.Combine(target, Path.GetRelativePath(source, file)));
            }
        }
        foreach (var file in Directory.EnumerateFiles(source))
            CopyFile(file, Path.Combine(target, Path.GetFileName(file)));
    }

    private static void CopyFile(string source, string target)
    {
        if (new FileInfo(source).Length >= LinkFrom && !source.EndsWith(".ini", StringComparison.OrdinalIgnoreCase))
            HardLink.CreateOrCopy(source, target);
        else File.Copy(source, target);
    }

    /// <summary>Deletes what only changing the mods again would need: nobody does, a new set is a new build.</summary>
    private static void DeleteLeftovers(string target, List<ServerModEntry> mods)
    {
        var folders = mods.Select(mod => TempestPathUtility.GetLocalV2ModDirectory(target, mod.Id))
            .SelectMany(mod => new[] { "files", "deltas", "shared" }.Select(name => Path.Combine(mod, name)))
            .Append(Path.Combine(target, ".tempest", "v2", "backup"));
        foreach (var folder in folders.Where(Directory.Exists)) Directory.Delete(folder, recursive: true);
    }

    /// <summary>
    /// Strips the packages the mods changed. <c>upk</c> takes a folder and needs the script packages
    /// beside the ones it reads, so both are gathered in a scratch folder.
    /// </summary>
    private static async Task StripAsync(string target, List<string> packages, CancellationToken cancellationToken)
    {
        foreach (var folder in packages.GroupBy(file => Path.GetDirectoryName(file)!))
        {
            var scratch = Path.Combine(target, ".tempest", StripFolder);
            Directory.CreateDirectory(scratch);
            try
            {
                var changed = folder.Select(file => Path.GetFileName(file)).ToHashSet(StringComparer.OrdinalIgnoreCase);
                foreach (var file in Directory.EnumerateFiles(folder.Key, "*.upk"))
                {
                    var name = Path.GetFileName(file);
                    if (changed.Contains(name)) File.Copy(file, Path.Combine(scratch, name));
                    else if (ServerContent.IsPreloadedPackage(name)) HardLink.CreateOrCopy(file, Path.Combine(scratch, name));
                }
                await ServerStrip.ConvertInPlaceAsync(scratch, cancellationToken);
                foreach (var name in changed)
                    File.Move(Path.Combine(scratch, name), Path.Combine(folder.Key, name), overwrite: true);
            }
            finally
            {
                Directory.Delete(scratch, recursive: true);
            }
        }
    }
}
