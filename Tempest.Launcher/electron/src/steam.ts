// Steam client detection and launch-and-wait helpers for Steam-authenticated instances.
import { execFile, spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { shell } from "electron";
import { handle } from "./ipc/handle.js";

const POLL_INTERVAL_MS = 1000;
const START_TIMEOUT_MS = 90_000;

function isPidAlive(pid: number): boolean {
	try {
		process.kill(pid, 0);
		return true;
	} catch {
		return false;
	}
}

async function isLinuxSteamPid(pid: number): Promise<boolean> {
	if (!Number.isInteger(pid) || pid <= 0 || !isPidAlive(pid)) return false;
	try {
		const cmdline = await fs.promises.readFile(`/proc/${pid}/cmdline`, "utf8");
		return cmdline.toLowerCase().includes("steam");
	} catch {
		return false;
	}
}

async function isLinuxSteamRunning(): Promise<boolean> {
	const home = os.homedir();
	const roots = [
		path.join(home, ".steam"),
		path.join(home, ".steam", "steam"),
		path.join(home, ".local", "share", "Steam"),
		path.join(home, ".var", "app", "com.valvesoftware.Steam", ".steam"),
		path.join(home, ".var", "app", "com.valvesoftware.Steam", "data", "Steam"),
	];
	for (const root of roots) {
		try {
			const pidText = await fs.promises.readFile(path.join(root, "steam.pid"), "utf8");
			const pid = Number.parseInt(pidText.trim(), 10);
			if (await isLinuxSteamPid(pid)) {
				await fs.promises.access(path.join(root, "steam.pipe"));
				return true;
			}
		} catch {
			// Not running from this root.
		}
	}
	return false;
}

function execSucceeds(file: string, args: string[]): Promise<string | null> {
	return new Promise((resolve) => {
		execFile(file, args, { windowsHide: true, timeout: 5_000 }, (err, stdout) => {
			resolve(err ? null : stdout);
		});
	});
}

async function isSteamRunning(): Promise<boolean> {
	if (process.platform === "win32") {
		const out = await execSucceeds("tasklist", ["/FI", "IMAGENAME eq steam.exe", "/NH"]);
		return out !== null && out.toLowerCase().includes("steam.exe");
	}
	if (process.platform === "darwin") {
		return (await execSucceeds("pgrep", ["-x", "steam_osx"])) !== null;
	}
	return isLinuxSteamRunning();
}

async function openSteam(): Promise<boolean> {
	try {
		await shell.openExternal("steam://open/main");
		return true;
	} catch {
		if (process.platform !== "linux") return false;
		try {
			const child = spawn("steam", [], { detached: true, stdio: "ignore" });
			child.on("error", () => {});
			child.unref();
			return true;
		} catch {
			return false;
		}
	}
}

let inflightLaunch: Promise<boolean> | null = null;

async function launchAndWaitForSteam(): Promise<boolean> {
	if (await isSteamRunning()) return true;
	if (!(await openSteam())) return false;

	const deadline = Date.now() + START_TIMEOUT_MS;
	while (Date.now() < deadline) {
		await new Promise((resolve) => setTimeout(resolve, POLL_INTERVAL_MS));
		if (await isSteamRunning()) return true;
	}
	return false;
}

handle("steam:is-running", () => isSteamRunning());

handle("steam:launch-and-wait", () => {
	inflightLaunch ??= launchAndWaitForSteam().finally(() => {
		inflightLaunch = null;
	});
	return inflightLaunch;
});
