const std = @import("std");

pub fn build(b: *std.Build) void {
    const optimize = b.standardOptimizeOption(.{});

    // faststart: startup-time fixes for the 8.1 Win64 client, injected by the CLI.
    const t64 = b.resolveTargetQuery(.{ .cpu_arch = .x86_64, .os_tag = .windows, .abi = .gnu });
    const t32 = b.resolveTargetQuery(.{ .cpu_arch = .x86, .os_tag = .windows, .abi = .gnu });

    const detourz64 = b.dependency("detourz", .{
        .target = t64,
        .optimize = optimize,
    }).module("detourz");

    const faststart = b.addLibrary(.{
        .linkage = .dynamic,
        .name = "faststart-windows_x86_64",
        .root_module = b.createModule(.{
            .target = t64,
            .optimize = optimize,
            .root_source_file = b.path("src/faststart.zig"),
            .link_libc = true,
        }),
    });
    faststart.root_module.addImport("detourz", detourz64);
    const faststart_rc = b.addWriteFiles().add("faststart.rc", versionResource("Tempest faststart", "faststart-windows_x86_64.dll"));
    faststart.root_module.addWin32ResourceFile(.{ .file = faststart_rc });
    b.installArtifact(faststart);

    // modloader (Win64): runtime Win32 filesystem redirection for .tempest/v3/.
    const modloader64 = b.addLibrary(.{
        .linkage = .dynamic,
        .name = "modloader-windows_x86_64",
        .root_module = b.createModule(.{
            .target = t64,
            .optimize = optimize,
            .root_source_file = b.path("src/modloader.zig"),
            .link_libc = true,
        }),
    });
    modloader64.root_module.addImport("detourz", detourz64);
    const ml64_rc = b.addWriteFiles().add("modloader64.rc", versionResource("Tempest V3 modloader", "modloader-windows_x86_64.dll"));
    modloader64.root_module.addWin32ResourceFile(.{ .file = ml64_rc });
    b.installArtifact(modloader64);

    // modloader (Win32): runtime Win32 filesystem redirection for .tempest/v3/.
    const detourz32 = b.dependency("detourz", .{
        .target = t32,
        .optimize = optimize,
    }).module("detourz");

    const modloader32 = b.addLibrary(.{
        .linkage = .dynamic,
        .name = "modloader-windows_x86",
        .root_module = b.createModule(.{
            .target = t32,
            .optimize = optimize,
            .root_source_file = b.path("src/modloader.zig"),
            .link_libc = true,
            // Its .debug_frame section would follow the resources, and the launcher's version
            // stamping only rewrites those when nothing but relocations comes after them.
            .strip = if (optimize == .Debug) null else true,
        }),
    });
    modloader32.root_module.addImport("detourz", detourz32);
    const ml32_rc = b.addWriteFiles().add("modloader32.rc", versionResource("Tempest V3 modloader (32-bit)", "modloader-windows_x86.dll"));
    modloader32.root_module.addWin32ResourceFile(.{ .file = ml32_rc });
    b.installArtifact(modloader32);

    // Host unit tests for pure-Zig modloader logic (path normalization, wildcards, manifest parsing).
    const host_target = b.graph.host;
    const path_tests = b.addTest(.{
        .root_module = b.createModule(.{
            .target = host_target,
            .optimize = .Debug,
            .root_source_file = b.path("src/modloader/path.zig"),
        }),
    });
    const manifest_tests = b.addTest(.{
        .root_module = b.createModule(.{
            .target = host_target,
            .optimize = .Debug,
            .root_source_file = b.path("src/modloader/manifest.zig"),
        }),
    });
    const dll_tests = b.addTest(.{
        .root_module = b.createModule(.{
            .target = host_target,
            .optimize = .Debug,
            .root_source_file = b.path("src/modloader/dll.zig"),
        }),
    });
    const test_step = b.step("test", "Run host unit tests for modloader path & manifest logic");
    test_step.dependOn(&b.addRunArtifact(path_tests).step);
    test_step.dependOn(&b.addRunArtifact(manifest_tests).step);
    test_step.dependOn(&b.addRunArtifact(dll_tests).step);

    // Wine integration test harness executables (opt-in via `zig build test-harness`).
    const harness64 = b.addExecutable(.{
        .name = "modloader_test_harness64",
        .root_module = b.createModule(.{
            .target = t64,
            .optimize = .Debug,
            .root_source_file = b.path("src/modloader_test_harness.zig"),
            .link_libc = true,
        }),
    });
    const harness32 = b.addExecutable(.{
        .name = "modloader_test_harness32",
        .root_module = b.createModule(.{
            .target = t32,
            .optimize = .Debug,
            .root_source_file = b.path("src/modloader_test_harness.zig"),
            .link_libc = true,
        }),
    });
    const harness_step = b.step("test-harness", "Build Wine test harness executables for modloader verification");
    harness_step.dependOn(&b.addInstallArtifact(harness64, .{}).step);
    harness_step.dependOn(&b.addInstallArtifact(harness32, .{}).step);
}

fn versionResource(comptime description: []const u8, comptime filename: []const u8) []const u8 {
    return "1 VERSIONINFO\n" ++
        "FILEVERSION 0,0,0,0\n" ++
        "PRODUCTVERSION 0,0,0,0\n" ++
        "FILEFLAGSMASK 0x3fL\n" ++
        "FILEOS 0x40004L\n" ++
        "FILETYPE 0x2L\n" ++
        "BEGIN\n" ++
        "  BLOCK \"StringFileInfo\"\n" ++
        "  BEGIN\n" ++
        "    BLOCK \"040904b0\"\n" ++
        "    BEGIN\n" ++
        "      VALUE \"CompanyName\", \"LowRezStudio\"\n" ++
        "      VALUE \"FileDescription\", \"" ++ description ++ "\"\n" ++
        "      VALUE \"FileVersion\", \"0.0.0\"\n" ++
        "      VALUE \"OriginalFilename\", \"" ++ filename ++ "\"\n" ++
        "      VALUE \"ProductName\", \"Tempest\"\n" ++
        "      VALUE \"ProductVersion\", \"0.0.0\"\n" ++
        "    END\n" ++
        "  END\n" ++
        "  BLOCK \"VarFileInfo\"\n" ++
        "  BEGIN\n" ++
        "    VALUE \"Translation\", 0x409, 1200\n" ++
        "  END\n" ++
        "END\n";
}
