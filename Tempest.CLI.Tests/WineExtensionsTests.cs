using System.Diagnostics;
using Tempest.CLI.Extensions;
using Xunit;

namespace Tempest.CLI.Tests;

/// <summary>Runs against a stand-in Proton whose tasklist prints a file, on Linux only.</summary>
public sealed class WineExtensionsTests : IDisposable
{
	private const string GameExe = "TempestTestGame.exe";

	private readonly string _root = Directory.CreateTempSubdirectory("tempest-wine-444090-").FullName;
	private readonly List<Process> _started = [];
	private string DataPath => Path.Combine(_root, "prefix");
	private string Tasklist => Path.Combine(_root, "tasklist.csv");

	public WineExtensionsTests()
	{
		if (!OperatingSystem.IsLinux()) return;
		var proton = Path.Combine(_root, "proton-dir");
		var wine = Path.Combine(proton, "files", "bin", "wine64");
		Directory.CreateDirectory(Path.GetDirectoryName(wine)!);
		File.WriteAllText(Path.Combine(proton, "proton"), "");
		File.WriteAllText(wine, $"#!/bin/sh\ncat '{Tasklist}'\n");
		File.SetUnixFileMode(wine, UnixFileMode.UserRead | UnixFileMode.UserExecute);
		Environment.SetEnvironmentVariable("PROTON", proton);
		Environment.SetEnvironmentVariable("WINEPREFIX", DataPath);
	}

	public void Dispose()
	{
		foreach (var process in _started)
		{
			process.Kill();
			process.Dispose();
		}
		foreach (var name in new[] { "PROTON", "WINEPREFIX", "WINEESYNC" }) Environment.SetEnvironmentVariable(name, null);
		Directory.Delete(_root, true);
	}

	/// <summary>
	/// Proton starts the game's wineserver with fsync where there is no ntsync. Without the same setting the
	/// injector exits before it does anything: no DLLs, no hashes, and the game dies with "Bad hash".
	/// </summary>
	[Fact]
	public void UseWineBinary_TakesTheSyncModeOfTheGamesWineserver()
	{
		if (!OperatingSystem.IsLinux()) return;
		Environment.SetEnvironmentVariable("WINEESYNC", "1");
		Start("/proton/files/bin/wineserver", ("WINEFSYNC", "1"), ("WINEESYNC", null));

		var helper = new Process { StartInfo = { FileName = "tasklist.exe" } }.UseWineBinary();

		Assert.Equal("1", helper.StartInfo.Environment["WINEFSYNC"]);
		Assert.Null(helper.StartInfo.Environment["WINEESYNC"]);
	}

	/// <summary>
	/// The mod DLLs of a second window went into the first one, and closing the first ended the second.
	/// </summary>
	[Fact]
	public async Task GetProcessId_FindsTheWindowOfThisLaunch()
	{
		if (!OperatingSystem.IsLinux()) return;
		Start($@"Z:\game\{GameExe}", ("TEMPEST_LAUNCH", "1:1"));
		File.WriteAllText(Tasklist, $"\"{GameExe}\",\"900\"\n");

		var launch = new Process { StartInfo = { FileName = GameExe } }.UseWine(useSteamRuntime: false);
		await WineExtensions.RememberOpenWindowsAsync(GameExe);
		Assert.Equal(0, await WineExtensions.GetProcessId(GameExe));

		Start($@"Z:\game\{GameExe}", ("TEMPEST_LAUNCH", launch.StartInfo.Environment["TEMPEST_LAUNCH"]));
		File.WriteAllText(Tasklist, $"\"{GameExe}\",\"300\"\n\"{GameExe}\",\"900\"\n");
		Assert.Equal(300, await WineExtensions.GetProcessId(GameExe));
	}

	/// <summary>Starts a process of the prefix that shows <paramref name="name"/> as its executable.</summary>
	private void Start(string name, params (string Name, string? Value)[] environment)
	{
		// bash reads its script from stdin and blocks while the pipe stays open. Unlike
		// `exec -a ... sleep`, this does not depend on the program ignoring argv[0]
		// (NixOS' coreutils is a multicall binary and dispatches on it).
		var start = new ProcessStartInfo("bash")
		{
			ArgumentList = { "-c", $"exec -a '{name}' bash -s" },
			RedirectStandardInput = true,
		};
		start.Environment["STEAM_COMPAT_DATA_PATH"] = DataPath;
		foreach (var (variable, value) in environment) start.Environment[variable] = value;
		var process = Process.Start(start)!;
		_started.Add(process);
		SpinWait.SpinUntil(() => File.ReadAllText($"/proc/{process.Id}/cmdline").StartsWith($"{name}\0"), TimeSpan.FromSeconds(5));
	}
}
