import { listen } from "$lib/platform/api";
import { formatLogTime } from "$lib/utils/json-log";
import type { LogLevel, ProcessLog } from "$lib/types/process";

const MAX_LOGS = 5000;
let nextLogId = 0;

// The array is replaced wholesale on every append, so keep it out of the deep
// proxy: otherwise every log batch proxies thousands of entry objects.
let logEntries = $state.raw<ProcessLog[]>([]);

export const logStore = {
	get value(): ProcessLog[] {
		return logEntries;
	},
	set value(next: ProcessLog[]) {
		logEntries = next;
	},
};

export interface LogOptions {
	source?: string;
	label?: string;
	timestamp?: number;
	/** Mirror the entry to the browser DevTools console (default: true). */
	console?: boolean;
}

const UE_WARNING_PATTERN = /^\[\d+(?:\.\d+)?\]\s*Warning:/i;
const UE_ERROR_PATTERN = /^\[\d+(?:\.\d+)?\]\s*(?:Error|Critical):/i;

export function inferGameLogLevel(line: string): LogLevel {
	if (UE_ERROR_PATTERN.test(line)) return "error";
	if (UE_WARNING_PATTERN.test(line)) return "warn";
	return "info";
}

function mirrorToConsole(entry: ProcessLog): void {
	const tag = entry.label ?? entry.source;
	const prefix = tag
		? `[${formatLogTime(entry.timestamp)}] [${tag}]`
		: `[${formatLogTime(entry.timestamp)}]`;
	switch (entry.level) {
		case "debug": {
			console.debug(prefix, entry.line);
			break;
		}
		case "warn": {
			console.warn(prefix, entry.line);
			break;
		}
		case "error": {
			console.error(prefix, entry.line);
			break;
		}
		default: {
			console.log(prefix, entry.line);
			break;
		}
	}
}

function pushEntries(
	lines: string[],
	level: LogLevel | ((line: string) => LogLevel),
	options: LogOptions = {},
): void {
	if (lines.length === 0) return;
	const timestamp = options.timestamp ?? Date.now();
	const source = options.source ?? "";
	const mirror = options.console !== false;

	const entries: ProcessLog[] = lines.map((line) => {
		const resolvedLevel = typeof level === "function" ? level(line) : level;
		const entry: ProcessLog = {
			id: nextLogId++,
			timestamp,
			level: resolvedLevel,
			line,
			error: resolvedLevel === "error",
			source,
			...(options.label ? { label: options.label } : {}),
		};
		if (mirror) mirrorToConsole(entry);
		return entry;
	});

	logStore.value = [...logStore.value, ...entries].slice(-MAX_LOGS);
}

export const logger = {
	log(level: LogLevel, source: string, message: string, options?: Omit<LogOptions, "source">) {
		pushEntries([message], level, { ...options, source });
	},
	debug(source: string, message: string, options?: Omit<LogOptions, "source">) {
		pushEntries([message], "debug", { ...options, source });
	},
	info(source: string, message: string, options?: Omit<LogOptions, "source">) {
		pushEntries([message], "info", { ...options, source });
	},
	warn(source: string, message: string, options?: Omit<LogOptions, "source">) {
		pushEntries([message], "warn", { ...options, source });
	},
	error(source: string, message: string, options?: Omit<LogOptions, "source">) {
		pushEntries([message], "error", { ...options, source });
	},
	batch(lines: string[], level: LogLevel | ((line: string) => LogLevel), options?: LogOptions) {
		pushEntries(lines, level, options);
	},
	clear() {
		logStore.value = [];
	},
};

let gameLogListenerStarted = false;

/** Subscribes once to in-game log lines streamed from the Electron host. */
export function initGameLogListener(): void {
	if (gameLogListenerStarted) return;
	gameLogListenerStarted = true;
	void listen("game-logs:lines", ({ id, label, lines, timestamp }) => {
		pushEntries(lines, inferGameLogLevel, {
			source: id,
			label,
			timestamp,
		});
	});
}
