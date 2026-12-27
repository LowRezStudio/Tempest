//! Parses `.tempest/v3/manifest.json` into immutable lookup tables for O(1)
//! path redirection and virtual directory enumeration.

const std = @import("std");
const path_util = @import("path.zig");

pub const RedirectEntry = struct {
    /// Original-case virtual filename (no directory prefix).
    name_w: [:0]const u16,
    name_a: [:0]const u8,
    /// Lowercase virtual filename for duplicate detection during directory enumeration.
    name_lower: []const u8,
    /// Real target path on disk (inside the shared cache or mod store).
    target_w: [:0]const u16,
    target_a: [:0]const u8,
    target_utf8: []const u8,
    exists_in_game: bool,
    /// True when target lives inside the instance's `<v3_dir>\resolved\` (legacy layout).
    /// False when target points directly to a shared store/cache file.
    is_resolved: bool,
};

pub const VirtualChild = union(enum) {
    file: *const RedirectEntry,
    dir: struct {
        name_w: [:0]const u16,
        name_a: [:0]const u8,
        name_lower: []const u8,
    },
};

pub const VirtualDir = struct {
    children: []const VirtualChild,
    has_overrides: bool,
};

pub const Manifest = struct {
    arena: std.heap.ArenaAllocator,
    game_root_lower: []const u8,
    /// Keyed by normalized lowercase full Windows virtual path.
    files: std.StringHashMapUnmanaged(*const RedirectEntry),
    /// Keyed by normalized lowercase full Windows directory path.
    dirs: std.StringHashMapUnmanaged(VirtualDir),
    count: usize,

    pub fn deinit(self: *Manifest) void {
        self.arena.deinit();
    }

    pub fn lookupFile(self: *const Manifest, norm_lower: []const u8) ?*const RedirectEntry {
        return self.files.get(norm_lower);
    }

    pub fn lookupDir(self: *const Manifest, norm_lower: []const u8) ?VirtualDir {
        return self.dirs.get(norm_lower);
    }
};

const JsonFile = struct {
    virtual: []const u8,
    target: []const u8,
    resolver: []const u8 = "",
    existsInGame: bool = false,
    size: u64 = 0,
};

const JsonManifest = struct {
    version: u32 = 1,
    gameRoot: []const u8 = "",
    files: []const JsonFile = &.{},
};

/// Parse `json_bytes` into a `Manifest` rooted at `game_root_override` (if non-null)
/// or the manifest's `gameRoot`.
pub fn parse(backing_allocator: std.mem.Allocator, json_bytes: []const u8, game_root_override: ?[]const u8) !Manifest {
    var arena = std.heap.ArenaAllocator.init(backing_allocator);
    errdefer arena.deinit();
    const a = arena.allocator();

    const parsed = try std.json.parseFromSlice(JsonManifest, a, json_bytes, .{
        .ignore_unknown_fields = true,
    });
    const doc = parsed.value;

    const raw_root = game_root_override orelse doc.gameRoot;
    const game_root_win = try path_util.toWindowsPath(a, raw_root);
    const game_root_lower = try path_util.normalizePath(a, game_root_win, true);
    const resolved_prefix_raw = try std.fmt.allocPrint(a, "{s}\\.tempest\\v3\\resolved", .{game_root_lower});

    var files: std.StringHashMapUnmanaged(*const RedirectEntry) = .empty;
    var dir_children: std.StringHashMapUnmanaged(std.ArrayListUnmanaged(VirtualChild)) = .empty;
    var dir_has_override: std.StringHashMapUnmanaged(bool) = .empty;
    var dir_seen_child: std.StringHashMapUnmanaged(std.StringHashMapUnmanaged(void)) = .empty;

    const ensureDir = struct {
        fn call(
            alloc: std.mem.Allocator,
            children_map: *std.StringHashMapUnmanaged(std.ArrayListUnmanaged(VirtualChild)),
            override_map: *std.StringHashMapUnmanaged(bool),
            seen_map: *std.StringHashMapUnmanaged(std.StringHashMapUnmanaged(void)),
            dir_key: []const u8,
        ) !void {
            if (!children_map.contains(dir_key)) {
                try children_map.put(alloc, dir_key, .empty);
                try override_map.put(alloc, dir_key, false);
                try seen_map.put(alloc, dir_key, .empty);
            }
        }
    }.call;

    for (doc.files) |f| {
        const virt_rel = try path_util.toWindowsPath(a, f.virtual);
        const virt_full_raw = if (game_root_win.len > 0 and game_root_win[game_root_win.len - 1] == '\\')
            try std.fmt.allocPrint(a, "{s}{s}", .{ game_root_win, virt_rel })
        else
            try std.fmt.allocPrint(a, "{s}\\{s}", .{ game_root_win, virt_rel });

        const virt_full_orig = try path_util.normalizePath(a, virt_full_raw, false);
        const virt_full_lower = try path_util.normalizePath(a, virt_full_raw, true);

        const target_win = try path_util.toWindowsPath(a, f.target);
        const target_lower = try path_util.normalizePath(a, target_win, true);
        const is_resolved = path_util.isUnderDir(target_lower, resolved_prefix_raw);

        const split_orig = path_util.splitDirName(virt_full_orig);
        const split_lower = path_util.splitDirName(virt_full_lower);

        const entry = try a.create(RedirectEntry);
        entry.* = .{
            .name_w = try path_util.utf8ToUtf16Z(a, split_orig.name),
            .name_a = try path_util.dupeZ(a, split_orig.name),
            .name_lower = split_lower.name,
            .target_w = try path_util.utf8ToUtf16Z(a, target_win),
            .target_a = try path_util.dupeZ(a, target_win),
            .target_utf8 = target_win,
            .exists_in_game = f.existsInGame,
            .is_resolved = is_resolved,
        };

        try files.put(a, virt_full_lower, entry);

        // Register parent directory and mark overrides / virtual children.
        try ensureDir(a, &dir_children, &dir_has_override, &dir_seen_child, split_lower.dir);
        if (f.existsInGame) {
            try dir_has_override.put(a, split_lower.dir, true);
        } else {
            const seen = dir_seen_child.getPtr(split_lower.dir).?;
            if (!seen.contains(split_lower.name)) {
                try seen.put(a, split_lower.name, {});
                try dir_children.getPtr(split_lower.dir).?.append(a, .{ .file = entry });
            }
        }

        // Register synthetic ancestor directories up to game_root_lower.
        var cur_orig = split_orig.dir;
        var cur_lower = split_lower.dir;
        while (cur_lower.len > game_root_lower.len and path_util.isUnderDir(cur_lower, game_root_lower)) {
            const parent_orig = path_util.splitDirName(cur_orig);
            const parent_lower = path_util.splitDirName(cur_lower);
            if (parent_lower.dir.len == 0 or std.mem.eql(u8, parent_lower.dir, cur_lower)) break;

            try ensureDir(a, &dir_children, &dir_has_override, &dir_seen_child, parent_lower.dir);
            const seen = dir_seen_child.getPtr(parent_lower.dir).?;
            if (!seen.contains(parent_lower.name)) {
                try seen.put(a, parent_lower.name, {});
                try dir_children.getPtr(parent_lower.dir).?.append(a, .{
                    .dir = .{
                        .name_w = try path_util.utf8ToUtf16Z(a, parent_orig.name),
                        .name_a = try path_util.dupeZ(a, parent_orig.name),
                        .name_lower = parent_lower.name,
                    },
                });
            }
            cur_orig = parent_orig.dir;
            cur_lower = parent_lower.dir;
        }
    }

    var dirs: std.StringHashMapUnmanaged(VirtualDir) = .empty;
    var it = dir_children.iterator();
    while (it.next()) |kv| {
        const list = kv.value_ptr;
        const has_ov = dir_has_override.get(kv.key_ptr.*) orelse false;
        try dirs.put(a, kv.key_ptr.*, .{
            .children = list.items,
            .has_overrides = has_ov,
        });
    }

    return .{
        .arena = arena,
        .game_root_lower = game_root_lower,
        .files = files,
        .dirs = dirs,
        .count = doc.files.len,
    };
}

test "parse manifest builds file redirects and virtual directory tree" {
    const json_text =
        \\{
        \\  "version": 1,
        \\  "gameRoot": "/home/user/game",
        \\  "files": [
        \\    {
        \\      "virtual": "ChaosGame/Config/DefaultEngine.ini",
        \\      "target": "/home/user/game/.tempest/v3/resolved/ChaosGame/Config/DefaultEngine.ini",
        \\      "resolver": "ini",
        \\      "existsInGame": true,
        \\      "size": 123
        \\    },
        \\    {
        \\      "virtual": "ChaosGame/CustomSub/NewDir/Asset.upk",
        \\      "target": "/home/user/.local/share/tempest/mods/m1/abcd/files/ChaosGame/CustomSub/NewDir/Asset.upk",
        \\      "resolver": "add",
        \\      "existsInGame": false,
        \\      "size": 456
        \\    }
        \\  ]
        \\}
    ;

    var m = try parse(std.testing.allocator, json_text, null);
    defer m.deinit();

    try std.testing.expectEqual(@as(usize, 2), m.count);

    const ini = m.lookupFile("z:\\home\\user\\game\\chaosgame\\config\\defaultengine.ini").?;
    try std.testing.expect(ini.exists_in_game);
    try std.testing.expect(ini.is_resolved);
    try std.testing.expectEqualStrings("Z:\\home\\user\\game\\.tempest\\v3\\resolved\\ChaosGame\\Config\\DefaultEngine.ini", ini.target_utf8);

    const asset = m.lookupFile("z:\\home\\user\\game\\chaosgame\\customsub\\newdir\\asset.upk").?;
    try std.testing.expect(!asset.exists_in_game);
    try std.testing.expect(!asset.is_resolved);

    const cfg_dir = m.lookupDir("z:\\home\\user\\game\\chaosgame\\config").?;
    try std.testing.expect(cfg_dir.has_overrides);
    try std.testing.expectEqual(@as(usize, 0), cfg_dir.children.len);

    const chaos_dir = m.lookupDir("z:\\home\\user\\game\\chaosgame").?;
    try std.testing.expect(chaos_dir.children.len >= 2);
}
