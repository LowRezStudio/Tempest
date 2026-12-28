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

	/// <summary>Windows loads the DLLs a program imports before the modloader is in, so its hooks miss them.</summary>
	[Theory]
	[InlineData("store")]
	[InlineData("d\u00e9p\u00f4t")]
	public async Task StartWithDll_LoadsAModsCopyOfAnImportedDll(string folder)
	{
		if (!OperatingSystem.IsWindows() || !Environment.Is64BitProcess) return;
		var system = Environment.GetFolderPath(Environment.SpecialFolder.System);
		var root = Directory.CreateTempSubdirectory("tempest-imports-").FullName;
		var copy = Path.Combine(Directory.CreateDirectory(Path.Combine(root, folder)).FullName, "iphlpapi.dll");
		File.Copy(Path.Combine(system, "iphlpapi.dll"), copy);
		try
		{
			using var process = await EarlyLaunch.StartWithDllAsync(
				Path.Combine(system, "ping.exe"), ["-n", "30", "127.0.0.1"], new Dictionary<string, string?>(),
				Path.Combine(system, "version.dll"), is64Bit: true, [],
				new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase) { ["iphlpapi.dll"] = copy });
			try
			{
				var loaded = process.Modules.Cast<ProcessModule>()
					.Where(m => m.ModuleName.Equals("iphlpapi.dll", StringComparison.OrdinalIgnoreCase))
					.Select(m => m.FileName);
				Assert.Equal([copy], loaded, StringComparer.OrdinalIgnoreCase);
			}
			finally
			{
				process.Kill();
				process.WaitForExit();
			}
		}
		finally
		{
			Directory.Delete(root, recursive: true);
		}
	}

	/// <summary>
	/// A DLL can forward its functions to one that only a mod has. No import names that one, and Windows looks for
	/// it before the modloader is in, but it does look in PATH.
	/// </summary>
	[Fact]
	public async Task StartWithDll_LetsWindowsFindDllsOnlyAModHas()
	{
		if (!OperatingSystem.IsWindows()) return;
		var system = Environment.GetFolderPath(Environment.SpecialFolder.System);
		var root = Directory.CreateTempSubdirectory("tempest-imports-").FullName;
		var added = Path.Combine(root, "tempest-added.dll");
		File.WriteAllText(added, "");
		try
		{
			using var process = await EarlyLaunch.StartWithDllAsync(
				Path.Combine(system, "where.exe"), ["/q", "tempest-added.dll"],
				new Dictionary<string, string?> { ["PATH"] = system },
				Path.Combine(system, "version.dll"), is64Bit: true, [],
				new Dictionary<string, string> { ["tempest-added.dll"] = added });
			await process.WaitForExitAsync();
			Assert.Equal(0, process.ExitCode);
		}
		finally
		{
			Directory.Delete(root, recursive: true);
		}
	}

	[Fact]
	public void ModDlls_AreTheOnesNextToTheExecutable()
	{
		var game = Path.Combine(Path.GetTempPath(), "game");
		var dlls = ModLoader.DllsNextTo(Path.Combine(game, "Binaries", "Win64", "Paladins.exe"), game, new Dictionary<string, string>
		{
			["binaries/win64/Voice.dll"] = "a",
			["Binaries/Win32/Voice.dll"] = "b",
			["Binaries/Win64/notes.md"] = "c",
			["Binaries/Win64/sub/Other.dll"] = "d",
		});
		Assert.Equal("a", Assert.Single(dlls).Value);
		Assert.Equal("a", dlls["VOICE.DLL"]);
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
