const std = @import("std");

pub fn build(b: *std.Build) void {
    const optimize = b.standardOptimizeOption(.{});

    // faststart: startup-time fixes for the 8.1 Win64 client, injected by the CLI.
    const t = b.resolveTargetQuery(.{ .cpu_arch = .x86_64, .os_tag = .windows, .abi = .gnu });
    const detourz = b.dependency("detourz", .{
        .target = t,
        .optimize = optimize,
    }).module("detourz");

    const lib = b.addLibrary(.{
        .linkage = .dynamic,
        .name = "faststart-windows_x86_64",
        .root_module = b.createModule(.{
            .target = t,
            .optimize = optimize,
            .root_source_file = b.path("src/faststart.zig"),
            .link_libc = true,
        }),
    });

    lib.root_module.addImport("detourz", detourz);

    // The DLL's version resource: code signing (.signpath) requires every signed file to carry the
    // product name and the version of the launcher it ships with (-Dversion=, set by build-cli.js).
    const version = b.option([]const u8, "version", "Product version of the launcher it ships with") orelse "0.0.0";
    const rc = b.addWriteFiles().add("faststart.rc", versionResource(b, version));
    lib.root_module.addWin32ResourceFile(.{ .file = rc });

    b.installArtifact(lib);
}

fn versionResource(b: *std.Build, version: []const u8) []const u8 {
    // FILEVERSION takes four numbers: the version's up to any pre-release or build suffix.
    var numbers = [4]u16{ 0, 0, 0, 0 };
    const core = std.mem.sliceTo(std.mem.sliceTo(version, '-'), '+');
    var parts = std.mem.splitScalar(u8, core, '.');
    for (&numbers) |*n| n.* = std.fmt.parseInt(u16, parts.next() orelse break, 10) catch 0;
    return b.fmt(
        \\1 VERSIONINFO
        \\FILEVERSION {0d},{1d},{2d},{3d}
        \\PRODUCTVERSION {0d},{1d},{2d},{3d}
        \\FILEFLAGSMASK 0x3fL
        \\FILEOS 0x40004L
        \\FILETYPE 0x2L
        \\BEGIN
        \\  BLOCK "StringFileInfo"
        \\  BEGIN
        \\    BLOCK "040904b0"
        \\    BEGIN
        \\      VALUE "CompanyName", "LowRezStudio"
        \\      VALUE "FileDescription", "Tempest faststart"
        \\      VALUE "FileVersion", "{4s}"
        \\      VALUE "OriginalFilename", "faststart-windows_x86_64.dll"
        \\      VALUE "ProductName", "Tempest"
        \\      VALUE "ProductVersion", "{4s}"
        \\    END
        \\  END
        \\  BLOCK "VarFileInfo"
        \\  BEGIN
        \\    VALUE "Translation", 0x409, 1200
        \\  END
        \\END
        \\
    , .{ numbers[0], numbers[1], numbers[2], numbers[3], version });
}
