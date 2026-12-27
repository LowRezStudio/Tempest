//! Pure-Zig path normalization, POSIX-to-Wine conversion, UTF-8/UTF-16 helpers,
//! and Windows wildcard matching for the V3 runtime modloader.

const std = @import("std");

/// Normalize a Windows or POSIX path in place-independent form:
/// - strips `\\?\` or `//?/` extended-length prefix
/// - converts `/` to `\`
/// - collapses duplicate `\` (preserving leading `\\` for UNC if present)
/// - resolves `.` and `..` segments
/// - ASCII-lowercases if `lowercase` is true
///
/// Caller owns the returned slice.
pub fn normalizePath(allocator: std.mem.Allocator, input: []const u8, lowercase: bool) ![]u8 {
    var s = input;
    // Handle POSIX absolute paths (from Linux/macOS manifests running under Wine).
    var posix_buf: ?[]u8 = null;
    defer if (posix_buf) |b| allocator.free(b);

    if (s.len >= 1 and s[0] == '/') {
        var tmp = try allocator.alloc(u8, s.len + 2);
        tmp[0] = 'Z';
        tmp[1] = ':';
        @memcpy(tmp[2..], s);
        posix_buf = tmp;
        s = tmp;
    }

    // Strip extended-length prefix \\?\ or //?/
    if (s.len >= 4 and
        (s[0] == '\\' or s[0] == '/') and
        (s[1] == '\\' or s[1] == '/') and
        s[2] == '?' and
        (s[3] == '\\' or s[3] == '/'))
    {
        s = s[4..];
    }

    // Detect drive prefix like C:\
    var drive: [2]u8 = undefined;
    var has_drive = false;
    if (s.len >= 2 and std.ascii.isAlphabetic(s[0]) and s[1] == ':') {
        drive[0] = if (lowercase) std.ascii.toLower(s[0]) else std.ascii.toUpper(s[0]);
        drive[1] = ':';
        has_drive = true;
        s = s[2..];
    }

    // Split on / and \, resolving . and ..
    var segments: std.ArrayListUnmanaged([]const u8) = .empty;
    defer segments.deinit(allocator);

    var i: usize = 0;
    while (i < s.len) {
        while (i < s.len and (s[i] == '\\' or s[i] == '/')) : (i += 1) {}
        if (i >= s.len) break;
        const start = i;
        while (i < s.len and s[i] != '\\' and s[i] != '/') : (i += 1) {}
        const seg = s[start..i];
        if (std.mem.eql(u8, seg, ".")) {
            continue;
        } else if (std.mem.eql(u8, seg, "..")) {
            if (segments.items.len > 0) {
                _ = segments.pop();
            }
        } else {
            try segments.append(allocator, seg);
        }
    }

    var out: std.ArrayListUnmanaged(u8) = .empty;
    errdefer out.deinit(allocator);

    if (has_drive) {
        try out.appendSlice(allocator, &drive);
        if (segments.items.len == 0) {
            try out.append(allocator, '\\');
        }
    }
    for (segments.items, 0..) |seg, idx| {
        if (has_drive or idx > 0) {
            try out.append(allocator, '\\');
        }
        for (seg) |c| {
            try out.append(allocator, if (lowercase) std.ascii.toLower(c) else c);
        }
    }
    return out.toOwnedSlice(allocator);
}

/// Split a normalized full path into `(dir, base_name)`.
/// Both slices borrow from `full_path`.
pub fn splitDirName(full_path: []const u8) struct { dir: []const u8, name: []const u8 } {
    if (std.mem.lastIndexOfScalar(u8, full_path, '\\')) |idx| {
        if (idx == 2 and full_path.len >= 3 and full_path[1] == ':') {
            return .{ .dir = full_path[0..3], .name = full_path[3..] };
        }
        return .{ .dir = full_path[0..idx], .name = full_path[idx + 1 ..] };
    }
    return .{ .dir = "", .name = full_path };
}

/// Return true if `full_path` is a direct child or nested inside `root` (both normalized lowercase).
pub fn isUnderDir(full_path: []const u8, root: []const u8) bool {
    if (full_path.len < root.len) return false;
    if (!std.mem.eql(u8, full_path[0..root.len], root)) return false;
    if (full_path.len == root.len) return true;
    return root.len > 0 and (root[root.len - 1] == '\\' or full_path[root.len] == '\\');
}

/// Convert a UTF-8 path from `manifest.json` to a Windows path (POSIX `/...` -> `Z:\...`, `/` -> `\`).
pub fn toWindowsPath(allocator: std.mem.Allocator, input: []const u8) ![]u8 {
    return normalizePath(allocator, input, false);
}

/// Case-insensitive Windows wildcard matcher supporting `*` and `?`.
pub fn wildcardMatch(pattern: []const u8, text: []const u8) bool {
    // Fast path for `*` or `*.*`
    if (std.mem.eql(u8, pattern, "*") or std.mem.eql(u8, pattern, "*.*")) {
        return true;
    }
    var pi: usize = 0;
    var ti: usize = 0;
    var star_pi: ?usize = null;
    var star_ti: usize = 0;

    while (ti < text.len) {
        if (pi < pattern.len and (pattern[pi] == '?' or std.ascii.toLower(pattern[pi]) == std.ascii.toLower(text[ti]))) {
            pi += 1;
            ti += 1;
        } else if (pi < pattern.len and pattern[pi] == '*') {
            star_pi = pi;
            star_ti = ti;
            pi += 1;
        } else if (star_pi) |sp| {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while (pi < pattern.len and pattern[pi] == '*') : (pi += 1) {}
    return pi == pattern.len;
}

/// Encode UTF-8 to a null-terminated UTF-16LE slice.
pub fn utf8ToUtf16Z(allocator: std.mem.Allocator, s: []const u8) ![:0]u16 {
    return std.unicode.utf8ToUtf16LeAllocZ(allocator, s);
}

/// Encode UTF-8 to a null-terminated byte slice.
pub fn dupeZ(allocator: std.mem.Allocator, s: []const u8) ![:0]u8 {
    return allocator.dupeZ(u8, s);
}

test "normalizePath handles slashes, dots, extended prefix, and POSIX paths" {
    const a = std.testing.allocator;

    const p1 = try normalizePath(a, "\\\\?\\C:\\Games/Paladins\\Binaries\\..\\ChaosGame//Config\\./DefaultEngine.ini", true);
    defer a.free(p1);
    try std.testing.expectEqualStrings("c:\\games\\paladins\\chaosgame\\config\\defaultengine.ini", p1);

    const p2 = try normalizePath(a, "/home/user/.local/share/tempest/mod.upk", false);
    defer a.free(p2);
    try std.testing.expectEqualStrings("Z:\\home\\user\\.local\\share\\tempest\\mod.upk", p2);

    const p3 = try normalizePath(a, "c:\\games\\test\\file.upk", true);
    defer a.free(p3);
    const sp = splitDirName(p3);
    try std.testing.expectEqualStrings("c:\\games\\test", sp.dir);
    try std.testing.expectEqualStrings("file.upk", sp.name);
}

test "wildcardMatch handles star, question mark, and case-insensitivity" {
    try std.testing.expect(wildcardMatch("*", "anything.upk"));
    try std.testing.expect(wildcardMatch("*.*", "noext"));
    try std.testing.expect(wildcardMatch("*.upk", "MAEVE_ASSETS_SF.UPK"));
    try std.testing.expect(!wildcardMatch("*.upk", "DefaultEngine.ini"));
    try std.testing.expect(wildcardMatch("test_?.bin", "TEST_1.BIN"));
    try std.testing.expect(!wildcardMatch("test_?.bin", "TEST_12.BIN"));
    try std.testing.expect(wildcardMatch("a*b*c", "axxxbyyyc"));
    try std.testing.expect(!wildcardMatch("a*b*c", "axxxbyyy"));
}
