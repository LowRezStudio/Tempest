namespace Tempest.CLI.Launcher;

/// <summary>
/// The Tempest V3 runtime modloader DLLs from <c>Tempest.Utils</c>: injected
/// before the game's entry point runs so Win32 filesystem hooks are active from
/// the very first file open.
/// </summary>
internal static class ModLoader
{
    public const string DllName64 = "modloader-windows_x86_64.dll";
    public const string DllName32 = "modloader-windows_x86.dll";

    public static string GetDllPath(string sidecarDirectory, bool is64Bit) =>
        Path.Combine(sidecarDirectory, is64Bit ? DllName64 : DllName32);
}
