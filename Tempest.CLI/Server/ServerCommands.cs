using ConsoleAppFramework;

namespace Tempest.CLI.Server;

internal sealed class ServerCommands
{
    /// <summary>
    /// Strips an installed client folder into a dedicated-server folder: the
    /// executable the Rift instance manager runs in server mode, the content it
    /// loads, and every package without the payload a server never reads.
    /// </summary>
    /// <param name="install">Installed game folder (Binaries/, ChaosGame/, Engine/); only read.</param>
    /// <param name="outDir">Server folder to write. Files there are overwritten, never deleted.</param>
    public async Task Strip(
        [Argument] string install,
        [Argument] string outDir,
        CancellationToken cancellationToken = default)
    {
        var source = Path.TrimEndingDirectorySeparator(Path.GetFullPath(install));
        var target = Path.TrimEndingDirectorySeparator(Path.GetFullPath(outDir));

        var cooked = Path.Combine(source, "ChaosGame", "CookedPCConsole");

        if (!Directory.Exists(cooked))
            throw new InvalidOperationException($"not a game folder (no ChaosGame/CookedPCConsole): {source}");

        var architecture = ServerContent.ArchitectureOfInstall(source);
        var executable = Path.Combine(source, "Binaries", architecture.ToString(), "Paladins.exe");

        if (!File.Exists(executable))
            throw new InvalidOperationException($"not a game folder (no {Path.GetRelativePath(source, executable)}): {source}");

        var cmp = OperatingSystem.IsLinux() ? StringComparison.Ordinal : StringComparison.OrdinalIgnoreCase;

        if (target.Equals(source, cmp) || target.StartsWith(source + Path.DirectorySeparatorChar, cmp))
            throw new InvalidOperationException($"the server folder must be outside the game folder: {target}");

        Console.Error.WriteLine($"== files ({architecture})");
        var (files, bytes) = Copy(source, target, architecture);

        Console.Error.WriteLine("== packages");
        await ServerStrip.ConvertAsync(cooked, target, cancellationToken);

        var total = Directory.EnumerateFiles(target, "*", SearchOption.AllDirectories).Sum(static f => new FileInfo(f).Length);
        Console.WriteLine(
            $"Server strip at {target}: {files} files copied ({ServerStrip.FormatBytes(bytes)}), " +
            $"{ServerStrip.FormatBytes(total)} in total");

        ServerStrip.MarkServerForm(target);
        Console.Error.WriteLine($"marker: ChaosGame/{ServerStrip.ServerCookedDir}/ (packages are server form)");
    }

    /// <summary>
    /// Makes a copy of a server folder with mods installed, for the Rift instance manager. Files the
    /// mods leave alone are linked, so the copy takes little space. Mods with code must be signed by
    /// a trusted key.
    /// </summary>
    /// <param name="server">Server folder (Binaries/, ChaosGame/, Engine/); only read.</param>
    /// <param name="outDir">Folder to write; it must not exist or be empty.</param>
    /// <param name="mods">The .tempest packages to install, separated by commas. What a mod depends on goes in before it.</param>
    /// <param name="json">Output as JSON</param>
    [Command("build-mods")]
    public async Task<int> BuildMods(
        [Argument] string server,
        [Argument] string outDir,
        string[] mods,
        bool json = false,
        CancellationToken cancellationToken = default)
    {
        var source = Path.TrimEndingDirectorySeparator(Path.GetFullPath(server));
        var target = Path.TrimEndingDirectorySeparator(Path.GetFullPath(outDir));

        ServerModReport report;
        if (!Directory.Exists(Path.Combine(source, "Binaries")) || !Directory.Exists(Path.Combine(source, "Engine")))
            report = new ServerModReport { Message = $"not a server folder (no Binaries/ and Engine/): {source}" };
        else if (Directory.Exists(target) && Directory.EnumerateFileSystemEntries(target).Any())
            report = new ServerModReport { Message = $"the output folder is not empty: {target}" };
        else report = await ServerModBuild.RunAsync(source, target, mods, cancellationToken);

        Console.WriteLine(json ? ServerModBuild.Serialize(report) : report.Message);
        return report.Success ? 0 : 1;
    }

    /// <summary>
    /// What a dedicated server would make of mods: installs them as <c>build-mods</c> does, in a
    /// scratch folder with only the game files they change, and deletes it. Needs no server.
    /// </summary>
    /// <param name="game">The game folder, holding Binaries, ChaosGame and Engine. Never written to.</param>
    /// <param name="mods">The .tempest packages.</param>
    /// <param name="json">Print the report as JSON.</param>
    [Command("check-mods")]
    public async Task<int> CheckMods(
        [Argument] string game,
        string[] mods,
        bool json = false,
        CancellationToken cancellationToken = default)
    {
        var source = Path.TrimEndingDirectorySeparator(Path.GetFullPath(game));
        ServerModReport report;
        if (!Directory.Exists(Path.Combine(source, "ChaosGame")))
            report = new ServerModReport { Message = $"not a game folder (no ChaosGame/): {source}" };
        else
        {
            var scratch = Directory.CreateTempSubdirectory("tempest-server-check-");
            try
            {
                report = await ServerModBuild.CheckAsync(source, scratch.FullName, mods, cancellationToken);
            }
            finally
            {
                scratch.Delete(recursive: true);
            }
        }

        Console.WriteLine(json ? ServerModBuild.Serialize(report) : report.Message);
        return report.Success ? 0 : 1;
    }

    private static (int Files, long Bytes) Copy(string source, string target, BinaryArchitecture architecture)
    {
        var files = 0;
        var bytes = 0L;
        foreach (var path in Directory.EnumerateFiles(source, "*", SearchOption.AllDirectories))
        {
            var relative = Path.GetRelativePath(source, path);
            if (!ServerContent.Keeps(relative, architecture) || ServerContent.IsPackage(relative))
                continue;

            var destination = Path.Combine(target, relative);
            Directory.CreateDirectory(Path.GetDirectoryName(destination)!);
            File.Copy(path, destination, overwrite: true);
            files += 1;
            bytes += new FileInfo(destination).Length;
        }

        return (files, bytes);
    }
}
