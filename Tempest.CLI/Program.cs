using System.Runtime.InteropServices;
using ConsoleAppFramework;
using Tempest.CLI.Launcher;
using Tempest.CLI.Marshal;
using Tempest.CLI.Build;
using Tempest.CLI.Rigby;
using Tempest.CLI.Server;
using Tempest.CLI.Mods;

var app = ConsoleApp.Create();

app.Add<LauncherCommands>();
app.Add<MarshalCommands>("marshal");
app.Add<BuildCommands>("build");
app.Add<RigbyCommands>("rigby");
app.Add<ModCommands>("mod");
app.Add<InstanceCommands>("instance");
app.Add<ServerCommands>("server");

if (!RuntimeInformation.IsOSPlatform(OSPlatform.Windows))
{
    app.Add<WineCommands>("wine");
}

app.Run(args);
