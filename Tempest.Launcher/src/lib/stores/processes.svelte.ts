import { logStore, logger } from "$lib/core/logger.svelte";
import { Command } from "$lib/platform/api";
import type { Process } from "$lib/types/process";

export const processesList = $state({ value: [] as Process[] });

export const processLogs = logStore;

export function appendProcessLog(line: string, error = false, source = ""): void {
	logger.batch([line], error ? "error" : "info", { source });
}

export function appendProcessLogs(lines: string[], error = false, source = ""): void {
	logger.batch(lines, error ? "error" : "info", { source });
}

export function clearProcessLogs(): void {
	logger.clear();
}

function appendLines(buffer: string, data: string, source: string, error: boolean): string {
	const combined = buffer + data;
	const lines = combined.split("\n");
	const leftover = lines.pop() ?? "";
	const complete = lines.filter((line) => line || error);
	if (complete.length > 0) appendProcessLogs(complete, error, source);
	return leftover;
}

export function logCommandOutput(command: Command<string>, source: string): void {
	let stdoutBuffer = "";
	let stderrBuffer = "";

	command.stdout.on("data", (data) => {
		stdoutBuffer = appendLines(stdoutBuffer, data, source, false);
	});

	command.stderr.on("data", (data) => {
		stderrBuffer = appendLines(stderrBuffer, data, source, true);
	});

	command.on("close", () => {
		if (stdoutBuffer) appendProcessLog(stdoutBuffer, false, source);
		if (stderrBuffer) appendProcessLog(stderrBuffer, true, source);
	});
}
