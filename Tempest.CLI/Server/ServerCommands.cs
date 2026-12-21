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
