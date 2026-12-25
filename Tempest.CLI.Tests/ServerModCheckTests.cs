using System.IO.Compression;
using Tempest.CLI.Server;
using Xunit;

namespace Tempest.CLI.Tests;

/// <summary>What <c>server check-mods</c> reports. Stripping needs <c>upk</c>, so no package here is one a server keeps.</summary>
public sealed class ServerModCheckTests : IDisposable
{
	private readonly string _root = Directory.CreateTempSubdirectory("tempest-check-tests-").FullName;

	private string Game => Path.Combine(_root, "game");

	public void Dispose() => Directory.Delete(_root, recursive: true);

	private void GameFile(string path, string text)
	{
		var file = Path.Combine(Game, path);
		Directory.CreateDirectory(Path.GetDirectoryName(file)!);
		File.WriteAllText(file, text);
	}

	private string Mod(string manifest, params string[] files)
	{
		var package = Path.Combine(_root, "mod.tempest");
		using var archive = ZipFile.Open(package, ZipArchiveMode.Create);
		foreach (var (name, text) in files.Select(file => (file, "[A]\nx=1\n")).Prepend(("manifest.toml", manifest)))
		{
			using var writer = new StreamWriter(archive.CreateEntry(name).Open());
			writer.Write(text);
		}

		return package;
	}

	private async Task<ServerModReport> CheckAsync(string package)
	{
		GameFile("Binaries/Win64/Paladins.exe", "exe");
		GameFile("Engine/Config/BaseEngine.ini", "engine");
		GameFile("ChaosGame/Config/DefaultGame.ini", "old");
		GameFile("ChaosGame/CookedPCConsole/GameUI_SF.upk", "old");
		var scratch = Directory.CreateDirectory(Path.Combine(_root, "scratch")).FullName;
		return await ServerModBuild.CheckAsync(Game, scratch, [package], CancellationToken.None);
	}

	private const string Manifest = "format = 3\n[mod]\nid = \"a-mod\"\nname = \"A mod\"\nversion = \"1.0.0\"\n";

	[Fact]
	public async Task TellsWhatAServerLeavesOut()
	{
		var report = await CheckAsync(Mod(Manifest, "files/ChaosGame/CookedPCConsole/GameUI_SF.upk", "files/ChaosGame/Config/DefaultGame.ini"));

		Assert.True(report.Success, report.Message);
		var mod = Assert.Single(report.Mods);
		Assert.Equal(["ChaosGame/CookedPCConsole/GameUI_SF.upk"], mod.LeftOut);
		Assert.Empty(mod.Missing);
		Assert.Empty(report.Files);
		Assert.Contains("x=1", File.ReadAllText(Path.Combine(_root, "scratch", "ChaosGame", "Config", "DefaultGame.ini")));
		Assert.Equal("old", File.ReadAllText(Path.Combine(Game, "ChaosGame", "Config", "DefaultGame.ini")));
		Assert.False(Directory.Exists(Path.Combine(Game, ".tempest")));
	}

	[Fact]
	public async Task ReportsMissingFilesAndModsInsteadOfFailing()
	{
		var report = await CheckAsync(Mod(Manifest + "dependencies = [\"other-mod>=1.0.0\"]\n", "deltas/ChaosGame/CookedPCConsole/Gone.upk.tdelta"));

		Assert.True(report.Success, report.Message);
		var mod = Assert.Single(report.Mods);
		Assert.Equal(["ChaosGame/CookedPCConsole/Gone.upk"], mod.Missing);
		Assert.Empty(mod.LeftOut);
		Assert.Equal(["other-mod>=1.0.0"], mod.Needs);
	}

	[Fact]
	public async Task SaysWhyAPackageIsRefused()
	{
		var report = await CheckAsync(Mod("format = 3\n"));

		Assert.False(report.Success);
		Assert.Contains("mod id", report.Message);
	}
}
