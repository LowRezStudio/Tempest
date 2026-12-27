// The native programs that ship next to the tempest CLI:
//   upk            applies mod deltas for the CLI, compresses packages for the cooker
//   faststart      the startup-fix DLL the CLI injects into the 8.1 Win64 client
//   inject32/64    start that client's DLLs and write its package hashes under Wine (not shipped on Windows)
//
// None of them holds the app's version (see stamp-version.js), so CI keeps them between releases
// for as long as their sources do not change.
//
// Usage: node scripts/native-tools.js <out dir>   builds them all
// Only Node's own modules here: CI runs this before the packages are installed.
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const windows = process.platform === "win32";
// Cargo reads it too, and then builds into a folder of that name.
const target = process.env.CARGO_BUILD_TARGET ?? "";

export const upkName = windows ? "upk.exe" : "upk";
export const faststartName = "faststart-windows_x86_64.dll";
export const modloader64Name = "modloader-windows_x86_64.dll";
export const modloader32Name = "modloader-windows_x86.dll";

// Zig <0.16 on macOS 26 needs the zign wrapper to link (same rule as the
// justfile's utils recipes); override with ZIG=.
const zig =
	process.env.ZIG ??
	(spawnSync("command", ["-v", "zign"], { shell: true }).status === 0 ? "zign" : "zig");

function run(command, args, cwd) {
	return new Promise((resolve, reject) => {
		spawn(command, args, { cwd: path.join(repo, cwd), stdio: "inherit" })
			.on("error", reject)
			.on("exit", (code) =>
				code === 0
					? resolve()
					: reject(new Error(`${command} ${args.join(" ")}: exit ${code}`)),
			);
	});
}

export async function buildUpk(dir) {
	await run(
		"cargo",
		["build", "--release", "-p", "tempest-assets", "--bin", "upk"],
		"Tempest.UnrealScript",
	);
	const built = path.join(repo, "Tempest.UnrealScript", "target", target, "release", upkName);
	fs.copyFileSync(built, path.join(dir, upkName));
}

export async function buildFaststart(dir) {
	await run(zig, ["build", "-Doptimize=ReleaseSafe"], "Tempest.Utils");
	for (const f of [faststartName, modloader64Name, modloader32Name]) {
		const built = path.join(repo, "Tempest.Utils", "zig-out", "bin", f);
		if (fs.existsSync(built)) fs.copyFileSync(built, path.join(dir, f));
	}
}

async function buildInjectors(dir) {
	if (windows) return;
	await run(zig, ["build", "-Doptimize=ReleaseSmall"], "Tempest.CLI/inject");
	const built = path.join(repo, "Tempest.CLI", "inject", "zig-out", "bin");
	for (const f of ["inject32.exe", "inject64.exe"]) {
		fs.copyFileSync(path.join(built, f), path.join(dir, f));
	}
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	if (!process.argv[2]) throw new Error("usage: node scripts/native-tools.js <out dir>");
	const dir = path.resolve(process.argv[2]);
	fs.mkdirSync(dir, { recursive: true });
	await Promise.all([buildUpk(dir), buildFaststart(dir), buildInjectors(dir)]);
	console.log(`${dir}: ${fs.readdirSync(dir).join(", ")}`);
}
