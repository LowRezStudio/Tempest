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
    // product name and the version of the launcher it ships with. The launcher's stamp-version.js
    // writes that version over this one, so that a new version does not need a new build.
    const rc = b.addWriteFiles().add("faststart.rc", version_resource);
    lib.root_module.addWin32ResourceFile(.{ .file = rc });

    b.installArtifact(lib);
}

const version_resource =
    \\1 VERSIONINFO
    \\FILEVERSION 0,0,0,0
    \\PRODUCTVERSION 0,0,0,0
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
    \\      VALUE "FileVersion", "0.0.0"
    \\      VALUE "OriginalFilename", "faststart-windows_x86_64.dll"
    \\      VALUE "ProductName", "Tempest"
    \\      VALUE "ProductVersion", "0.0.0"
    \\    END
    \\  END
    \\  BLOCK "VarFileInfo"
    \\  BEGIN
    \\    VALUE "Translation", 0x409, 1200
    \\  END
    \\END
    \\
;
