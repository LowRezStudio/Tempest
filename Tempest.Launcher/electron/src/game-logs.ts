// Cross-platform tailer for Unreal Engine's in-game log files (Launch.log, Launch_2.log, ...).
// Uses polling instead of fs.watch because Wine/Proton, network mounts, and Windows file
// locking routinely drop or delay filesystem events while the game holds the file open.
import fs from "node:fs/promises";
import path from "node:path";
import { getMainWindow } from "./app-state.js";
import { handle } from "./ipc/handle.js";

const POLL_INTERVAL_MS = 500;
const CLOCK_SLACK_MS = 2000;
const MAX_INITIAL_BYTES = 256 * 1024;
const LOG_FILE_PATTERN = /^Launch(_\d+)?\.log$/i;

interface FileCursor {
	offset: number;
	partial: string;
}

interface Watcher {
	id: string;
	folder: string;
	label: string;
	startedAt: number;
	files: Map<string, FileCursor>;
	timer: ReturnType<typeof setInterval>;
	polling: boolean;
}

const watchers = new Map<string, Watcher>();

function emitLines(watcher: Watcher, file: string, lines: string[]): void {
	if (lines.length === 0) return;
	const window = getMainWindow();
	if (!window || window.isDestroyed() || window.webContents.isDestroyed()) return;
	window.webContents.send("game-logs:lines", {
		id: watcher.id,
		label: watcher.label,
		file,
		lines,
		timestamp: Date.now(),
	});
}

async function readChunk(filePath: string, start: number, length: number): Promise<string> {
	const opened = await fs.open(filePath, "r");
	try {
		const buffer = Buffer.alloc(length);
		const { bytesRead } = await opened.read(buffer, 0, length, start);
		return buffer.subarray(0, bytesRead).toString("utf8");
	} finally {
		await opened.close();
	}
}

async function pollWatcher(watcher: Watcher): Promise<void> {
	if (watcher.polling) return;
	watcher.polling = true;
	try {
		const names = await fs.readdir(watcher.folder).catch(() => [] as string[]);
		for (const name of names) {
			if (!LOG_FILE_PATTERN.test(name)) continue;
			const filePath = path.join(watcher.folder, name);
			const stat = await fs.stat(filePath).catch(() => null);
			if (!stat || !stat.isFile()) continue;
			if (stat.mtimeMs < watcher.startedAt - CLOCK_SLACK_MS) continue;

			let cursor = watcher.files.get(name);
			if (!cursor) {
				const initialOffset =
					stat.size > MAX_INITIAL_BYTES ? stat.size - MAX_INITIAL_BYTES : 0;
				cursor = { offset: initialOffset, partial: "" };
				watcher.files.set(name, cursor);
			} else if (stat.size < cursor.offset) {
				// File was truncated or rotated by a new game launch.
				cursor.offset = 0;
				cursor.partial = "";
			}

			if (stat.size <= cursor.offset) continue;
			const chunk = await readChunk(filePath, cursor.offset, stat.size - cursor.offset);
			cursor.offset = stat.size;

			const combined = cursor.partial + chunk;
			const parts = combined.split(/\r?\n/);
			cursor.partial = parts.pop() ?? "";
			const complete = parts.filter((line) => line.length > 0);
			emitLines(watcher, name, complete);
		}
	} catch {
		// Transient read/stat errors are retried on the next tick.
	} finally {
		watcher.polling = false;
	}
}

export function stopGameLogWatcher(id: string): void {
	const watcher = watchers.get(id);
	if (!watcher) return;
	clearInterval(watcher.timer);
	// Flush any trailing line left without a newline.
	for (const [file, cursor] of watcher.files) {
		if (cursor.partial.length > 0) {
			emitLines(watcher, file, [cursor.partial]);
			cursor.partial = "";
		}
	}
	watchers.delete(id);
}

export function stopAllGameLogWatchers(): void {
	for (const id of watchers.keys()) {
		stopGameLogWatcher(id);
	}
}

handle("game-logs:start", (_event, { id, folder, label, startedAt }) => {
	stopGameLogWatcher(id);
	const watcher: Watcher = {
		id,
		folder,
		label,
		startedAt,
		files: new Map(),
		timer: setInterval(() => {
			void pollWatcher(watcher);
		}, POLL_INTERVAL_MS),
		polling: false,
	};
	watchers.set(id, watcher);
	void pollWatcher(watcher);
});

handle("game-logs:stop", (_event, { id }) => {
	stopGameLogWatcher(id);
});
