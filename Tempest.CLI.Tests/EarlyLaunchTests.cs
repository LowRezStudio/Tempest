using System.Diagnostics;
using System.Runtime.InteropServices;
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

	/// <summary>
	/// Windows gives a process started by a debugger its slow debug heap for as long as it runs, also after the
	/// debugger has let go. The game then takes minutes to start and looks hung.
	/// </summary>
	[Fact]
	public async Task StartWithDll_LeavesTheDebugHeapOff()
	{
		if (!OperatingSystem.IsWindows() || !Environment.Is64BitProcess) return;
		var system = Environment.GetFolderPath(Environment.SpecialFolder.System);
		using var process = await EarlyLaunch.StartWithDllAsync(
			Path.Combine(system, "ping.exe"), ["-n", "30", "127.0.0.1"], new Dictionary<string, string?>(),
			Path.Combine(system, "version.dll"), is64Bit: true, []);
		try
		{
			// FLG_HEAP_ENABLE_TAIL_CHECK | FLG_HEAP_ENABLE_FREE_CHECK | FLG_HEAP_VALIDATE_PARAMETERS
			Assert.Equal(0u, ReadNtGlobalFlag(process) & 0x70u);
		}
		finally
		{
			process.Kill();
		}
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

	private static uint ReadNtGlobalFlag(Process process)
	{
		var info = new IntPtr[6];
		Assert.Equal(0, NtQueryInformationProcess(process.Handle, 0, info, info.Length * IntPtr.Size, out _));
		var flag = new byte[4];
		// info[1] is the address of the PEB, where a 64-bit process has NtGlobalFlag at 0xBC.
		Assert.True(ReadProcessMemory(process.Handle, info[1] + 0xBC, flag, flag.Length, out _));
		return BitConverter.ToUInt32(flag);
	}

	[DllImport("ntdll.dll")]
	private static extern int NtQueryInformationProcess(IntPtr process, int infoClass, [Out] IntPtr[] info, int size, out int returned);

	[DllImport("kernel32.dll", SetLastError = true)]
	private static extern bool ReadProcessMemory(IntPtr process, IntPtr address, [Out] byte[] buffer, nint size, out nint read);
}
