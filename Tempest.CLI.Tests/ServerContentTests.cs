using Tempest.CLI.Server;
using Xunit;

namespace Tempest.CLI.Tests;

public class ServerContentTests
{
	public static TheoryData<string, bool> Packages()
	{
		using var stream = typeof(ServerContentTests).Assembly.GetManifestResourceStream("client-only-packages.txt")!;
		using var reader = new StreamReader(stream);
		var data = new TheoryData<string, bool>();
		while (reader.ReadLine() is { } line)
		{
			if (line.Length == 0 || line.StartsWith('#'))
				continue;
			var parts = line.Split(' ');
			data.Add(parts[1], parts[0] == "client");
		}

		return data;
	}

	[Theory]
	[MemberData(nameof(Packages))]
	public void LeavesOutWhatOnlyAScreenLoads(string package, bool clientOnly)
	{
		Assert.Equal(clientOnly, ServerContent.IsClientOnlyPackage(package + ".upk"));
		Assert.Equal(!clientOnly,
			ServerContent.Keeps($"ChaosGame/CookedPCConsole/{package}.upk", BinaryArchitecture.Win64));
	}
}
