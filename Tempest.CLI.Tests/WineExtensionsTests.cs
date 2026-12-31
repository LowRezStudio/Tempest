using System.Diagnostics;
using Tempest.CLI.Extensions;
using Xunit;

namespace Tempest.CLI.Tests;

public sealed class WineExtensionsTests
{
	/// <summary>
	/// Proton starts the game's wineserver with fsync where there is no ntsync. Without the same setting the
	/// injector exits before it does anything: no DLLs, no hashes, and the game dies with "Bad hash".
	/// </summary>
	[Fact]
	public void UseWineBinary_TakesTheSyncModeOfTheGamesWineserver()
	{
		if (!OperatingSystem.IsLinux()) return;
		var root = Directory.CreateTempSubdirectory("tempest-wine-444090-").FullName;
		var proton = Path.Combine(root, "proton-dir");
		var dataPath = Path.Combine(root, "prefix");
		Directory.CreateDirectory(Path.Combine(proton, "files", "bin"));
		File.WriteAllText(Path.Combine(proton, "proton"), "");
		File.WriteAllText(Path.Combine(proton, "files", "bin", "wine64"), "");
		Environment.SetEnvironmentVariable("PROTON", proton);
		Environment.SetEnvironmentVariable("WINEPREFIX", dataPath);
		Environment.SetEnvironmentVariable("WINEESYNC", "1");

		var start = new ProcessStartInfo("bash", ["-c", "exec -a /proton/files/bin/wineserver sleep 60"]);
		start.Environment["STEAM_COMPAT_DATA_PATH"] = dataPath;
		start.Environment["WINEFSYNC"] = "1";
		start.Environment.Remove("WINEESYNC");
		using var server = Process.Start(start)!;
		try
		{
			SpinWait.SpinUntil(() => File.ReadAllText($"/proc/{server.Id}/cmdline").Contains("wineserver\0"), TimeSpan.FromSeconds(5));
			var helper = new Process { StartInfo = { FileName = "tasklist.exe" } }.UseWineBinary();
			Assert.Equal("1", helper.StartInfo.Environment["WINEFSYNC"]);
			Assert.Null(helper.StartInfo.Environment["WINEESYNC"]);
		}
		finally
		{
			server.Kill();
			foreach (var name in new[] { "PROTON", "WINEPREFIX", "WINEESYNC" }) Environment.SetEnvironmentVariable(name, null);
			Directory.Delete(root, true);
		}
	}
}
