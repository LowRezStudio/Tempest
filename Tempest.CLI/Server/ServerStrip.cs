using System.Diagnostics;
using Tempest.CLI.Mods;

namespace Tempest.CLI.Server;

/// <summary>Runs <c>upk server strip</c> and marks converted game roots.</summary>
internal static class ServerStrip
{
    public const string ServerCookedDir = "CookedPCServer";
    public static readonly string[] CookedDirs = ["CookedPCConsole", ServerCookedDir];

    /// <summary>The directory holding <c>ChaosGame/CookedPCConsole</c> (at root or nested one level).</summary>
    public static string? FindGameRoot(string outRoot)
    {
        if (Directory.Exists(Path.Combine(outRoot, "ChaosGame", "CookedPCConsole")))
            return outRoot;

        return Directory.EnumerateDirectories(outRoot)
            .FirstOrDefault(static dir => Directory.Exists(Path.Combine(dir, "ChaosGame", "CookedPCConsole")));
    }

    /// <summary>Converts existing cooked folders of a game root in place.</summary>
    public static async Task InPlaceAsync(string gameRoot, CancellationToken cancellationToken)
    {
        var report = Path.Combine(gameRoot, "server-report.json");
        foreach (var cookedDir in CookedDirs)
        {
            var cooked = Path.Combine(gameRoot, "ChaosGame", cookedDir);
            if (Directory.Exists(cooked))
                await RunAsync([cooked, "--in-place", "--report", report], cancellationToken);
        }

        MarkServerForm(gameRoot);
    }

    /// <summary>Converts every package of one folder where it is, leaving none out.</summary>
    public static Task ConvertInPlaceAsync(string folder, CancellationToken cancellationToken) =>
        RunAsync([folder, "--in-place", "--keep-client-only"], cancellationToken);

    /// <summary>Writes converted packages of a client's cooked folder into <paramref name="serverGameRoot"/>.</summary>
    public static Task ConvertAsync(string clientCooked, string serverGameRoot, CancellationToken cancellationToken)
    {
        var cooked = Path.Combine(serverGameRoot, "ChaosGame", "CookedPCConsole");
        Directory.CreateDirectory(cooked);
        return RunAsync(
            [clientCooked, "-o", cooked, "--report", Path.Combine(serverGameRoot, "server-report.json")],
            cancellationToken);
    }

    /// <summary>
    /// Creates <c>ChaosGame/CookedPCServer/README.txt</c>, which tells the launcher to add
    /// <c>-seekfreeloadingserver</c> next to <c>-seekfreeloadingpcconsole</c>.
    /// </summary>
    public static void MarkServerForm(string gameRoot)
    {
        var marker = Path.Combine(gameRoot, "ChaosGame", ServerCookedDir);
        Directory.CreateDirectory(marker);
        var note = Path.Combine(marker, "README.txt");
        if (File.Exists(note))
            return;

        File.WriteAllText(note,
            """
            This folder marks a dedicated-server build: the packages in CookedPCConsole hold the
            server form (no mesh GPU buffers, no textures or audio, shader maps only where the
            renderer reads them at startup). The launcher reads that and starts the executable with
            -seekfreeloadingserver next to -seekfreeloadingpcconsole.

            Keep the folder. Without it the executable loads the packages as client content and the
            first map crashes.
            """);
    }

    public static string FormatBytes(long bytes) => bytes switch
    {
        >= 1_000_000_000 => $"{bytes / 1e9:0.00} GB",
        >= 1_000_000 => $"{bytes / 1e6:0.0} MB",
        >= 1_000 => $"{bytes / 1e3:0.0} kB",
        _ => $"{bytes} B",
    };

    private static async Task RunAsync(string[] arguments, CancellationToken cancellationToken)
    {
        var start = new ProcessStartInfo(DeltaResolver.FindUpk())
        {
            UseShellExecute = false,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            CreateNoWindow = true,
        };
        start.ArgumentList.Add("server");
        start.ArgumentList.Add("strip");
        foreach (var argument in arguments)
            start.ArgumentList.Add(argument);

        using var process = Process.Start(start) ?? throw new InvalidOperationException("could not start upk");
        var drain = Task.WhenAll(
            PumpAsync(process.StandardOutput, cancellationToken),
            PumpAsync(process.StandardError, cancellationToken));
        await process.WaitForExitAsync(cancellationToken);
        await drain;

        if (process.ExitCode != 0)
            throw new InvalidOperationException($"upk server strip exited {process.ExitCode}");
    }

    private static async Task PumpAsync(StreamReader reader, CancellationToken cancellationToken)
    {
        while (await reader.ReadLineAsync(cancellationToken) is { } line)
            Console.Error.WriteLine(line);
    }
}
