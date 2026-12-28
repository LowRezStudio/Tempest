//! Which file a `LoadLibrary` call means, for the DLLs mods put next to the game's executable.

const std = @import("std");

const LOAD_LIBRARY_SEARCH_APPLICATION_DIR = 0x200;
const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS = 0x1000;

/// The path a DLL name without a folder is looked for first, next to the executable. Null when the
/// name has a folder of its own, or when the caller leaves the executable's folder out of the search.
/// `search_path` is `LdrLoadDll`'s first argument: `LoadLibraryEx` flags when its lowest bit is set.
pub fn besideExecutable(out: []u8, exe_dir: []const u8, name: []const u8, search_path: usize) ?[]const u8 {
    if (name.len == 0 or std.mem.indexOfAny(u8, name, "\\/:") != null) return null;
    if (search_path & 1 != 0) {
        const search = search_path & 0x7F00;
        if (search != 0 and search & (LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) == 0) return null;
    }
    const has_dot = std.mem.indexOfScalar(u8, name, '.') != null;
    const file = if (name[name.len - 1] == '.') name[0 .. name.len - 1] else name;
    const path = std.fmt.bufPrint(out, "{s}\\{s}{s}", .{ exe_dir, file, if (has_dot) "" else ".dll" }) catch return null;
    for (path) |*c| c.* = std.ascii.toLower(c.*);
    return path;
}

test "a plain name is looked for next to the executable" {
    var buf: [128]u8 = undefined;
    const dir = "c:\\game\\binaries\\win64";
    try std.testing.expectEqualStrings("c:\\game\\binaries\\win64\\voice.dll", besideExecutable(&buf, dir, "Voice.dll", 1).?);
    // LoadLibrary adds the extension, unless the name ends in a dot.
    try std.testing.expectEqualStrings("c:\\game\\binaries\\win64\\voice.dll", besideExecutable(&buf, dir, "voice", 1).?);
    try std.testing.expectEqualStrings("c:\\game\\binaries\\win64\\voice", besideExecutable(&buf, dir, "voice.", 1).?);
    // A real search path instead of flags: the pointer is even.
    try std.testing.expect(besideExecutable(&buf, dir, "voice.dll", 0x12340) != null);
}

test "a name with a folder is not, nor a search without the executable's folder" {
    var buf: [128]u8 = undefined;
    const dir = "c:\\game";
    try std.testing.expect(besideExecutable(&buf, dir, "sub\\voice.dll", 1) == null);
    try std.testing.expect(besideExecutable(&buf, dir, "c:/x/voice.dll", 1) == null);
    try std.testing.expect(besideExecutable(&buf, dir, "", 1) == null);
    const system32 = 0x800;
    const application_dir = 0x200;
    const default_dirs = 0x1000;
    try std.testing.expect(besideExecutable(&buf, dir, "voice.dll", system32 | 1) == null);
    try std.testing.expect(besideExecutable(&buf, dir, "voice.dll", system32 | application_dir | 1) != null);
    try std.testing.expect(besideExecutable(&buf, dir, "voice.dll", default_dirs | 1) != null);
    var small: [8]u8 = undefined;
    try std.testing.expect(besideExecutable(&small, dir, "voice.dll", 1) == null);
}
