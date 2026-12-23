using System.Runtime.InteropServices;

namespace Tempest.CLI.Server;

internal static class HardLink
{
    /// <summary>Links <paramref name="target"/> to the file at <paramref name="source"/>; copies it where the file system cannot link.</summary>
    public static void CreateOrCopy(string source, string target)
    {
        var linked = OperatingSystem.IsWindows() ? CreateHardLinkW(target, source, 0) : Link(source, target) == 0;
        if (!linked) File.Copy(source, target);
    }

    /// <summary>Gives the file its own copy of the contents, so writing to it no longer changes the files it was linked with.</summary>
    public static void Detach(string path)
    {
        var copy = path + ".tempest-copy";
        File.Copy(path, copy, overwrite: true);
        File.Move(copy, path, overwrite: true);
    }

    [DllImport("libc", EntryPoint = "link")]
    private static extern int Link([MarshalAs(UnmanagedType.LPUTF8Str)] string source, [MarshalAs(UnmanagedType.LPUTF8Str)] string target);

    [DllImport("kernel32", CharSet = CharSet.Unicode, ExactSpelling = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool CreateHardLinkW(string target, string source, nint security);
}
