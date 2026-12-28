using System.Diagnostics;
using Tempest.CLI.Extensions;
using Tempest.CLI.Launcher;
using Xunit;

namespace Tempest.CLI.Tests;

/// <summary>
/// A V3 launch on Windows hands back a process it looked up by id, not one <see cref="Process.Start()"/>
/// started, and .NET refuses to give the StartInfo of those.
/// </summary>
public sealed class EarlyLaunchTests
{
	[Fact]
	public void DebugEvent_LoadsWithTheSizeWindowsWrites()
	{
		if (!Environment.Is64BitProcess) return;
		var type = typeof(EarlyLaunch).Assembly.GetType($"{typeof(EarlyLaunch).FullName}+DEBUG_EVENT", throwOnError: true)!;
		Assert.Equal(176, System.Runtime.InteropServices.Marshal.SizeOf(type));
	}

	[Fact]
	public async Task StartWithDll_RunsTheProgramAndReportsItsExitCode()
	{
		if (!OperatingSystem.IsWindows()) return;
		var system = Environment.GetFolderPath(Environment.SpecialFolder.System);
		using var process = await EarlyLaunch.StartWithDllAsync(
			Path.Combine(system, "cmd.exe"), ["/c", "exit", "7"], new Dictionary<string, string?>(),
			Path.Combine(system, "version.dll"), is64Bit: true, []);
		await process.WaitForExitAsync();
		Assert.Equal(7, process.ExitCode);
	}

	[Fact]
	public async Task KillProcessTree_StopsAProcessLookedUpById()
	{
		using var started = StartSleeper();
		using var found = Process.GetProcessById(started.Id);
		try
		{
			await WineExtensions.KillProcessTree(found, sweepPrefix: false);
			Assert.True(started.WaitForExit(5000));
		}
		finally
		{
			if (!started.HasExited) started.Kill();
		}
	}

	[Fact]
	public async Task Diagnostics_StartOnAProcessLookedUpById()
	{
		var root = Directory.CreateTempSubdirectory("tempest-diagnostics-").FullName;
		using var started = StartSleeper();
		try
		{
			var game = Path.Combine(root, "game");
			Directory.CreateDirectory(Path.Combine(game, "Binaries"));
			Directory.CreateDirectory(Path.Combine(game, "Engine"));
			using var found = Process.GetProcessById(started.Id);
			await using var diagnostics = new GameDiagnostics(Path.Combine(root, "out"));
			diagnostics.Start(found, game);
			Assert.Equal(Path.Combine(game, "mods"), diagnostics.DevModsPath);
			// Disposing waits for the watched process.
			started.Kill();
			started.WaitForExit();
		}
		finally
		{
			if (!started.HasExited) started.Kill();
			Directory.Delete(root, recursive: true);
		}
	}

	private static Process StartSleeper() => OperatingSystem.IsWindows()
		? Process.Start(new ProcessStartInfo("ping", "-n 30 127.0.0.1") { CreateNoWindow = true })!
		: Process.Start("sleep", "30");
}
