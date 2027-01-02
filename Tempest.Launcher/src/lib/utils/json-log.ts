import { ansiRuns, normalizeLine } from "$lib/utils/ansi";
import type { ProcessLog } from "$lib/types/process";

export interface ParsedLogJson {
	/** Text before the JSON payload (empty when the entire line is JSON). */
	prefix: string;
	/** Parsed JSON object or array. */
	value: Record<string, unknown> | unknown[];
	/** Raw JSON substring. */
	raw: string;
}

export function plainLogText(line: string): string {
	return ansiRuns(normalizeLine(line))
		.map((run) => run.text)
		.join("");
}

export function formatLogTime(timestamp: number): string {
	const d = new Date(timestamp);
	const hh = String(d.getHours()).padStart(2, "0");
	const mm = String(d.getMinutes()).padStart(2, "0");
	const ss = String(d.getSeconds()).padStart(2, "0");
	const ms = String(d.getMilliseconds()).padStart(3, "0");
	return `${hh}:${mm}:${ss}.${ms}`;
}

export function rawLogText(log: ProcessLog, showPrefix: boolean): string {
	const time = `[${formatLogTime(log.timestamp)}]`;
	const tag = log.label ?? log.source;
	const prefix = showPrefix && tag ? ` [${tag}]` : "";
	return `${time}${prefix} ${log.line}`;
}

function tryParseContainer(candidate: string): Record<string, unknown> | unknown[] | null {
	try {
		const parsed: unknown = JSON.parse(candidate);
		if (parsed !== null && typeof parsed === "object") {
			return parsed as Record<string, unknown> | unknown[];
		}
	} catch {
		// Not valid JSON.
	}
	return null;
}

// Extracts a JSON object or array from a log line.
// Supports pure JSON lines as well as prefixed lines like `Restore args: ["a", "b"]`.
export function parseLogJson(plainText: string): ParsedLogJson | null {
	const trimmed = plainText.trim();
	if (!trimmed) return null;

	const firstChar = trimmed[0];
	if (firstChar === "{" || firstChar === "[") {
		const lastChar = trimmed.at(-1);
		if ((firstChar === "{" && lastChar === "}") || (firstChar === "[" && lastChar === "]")) {
			const value = tryParseContainer(trimmed);
			if (value) return { prefix: "", value, raw: trimmed };
		}
	}

	const braceAt = trimmed.indexOf("{");
	const bracketAt = trimmed.indexOf("[");
	let start = -1;
	if (braceAt > 0 && bracketAt > 0) start = Math.min(braceAt, bracketAt);
	else if (braceAt > 0) start = braceAt;
	else if (bracketAt > 0) start = bracketAt;

	if (start <= 0) return null;
	const opener = trimmed[start];
	const closer = opener === "{" ? "}" : "]";
	if (trimmed.at(-1) !== closer) return null;

	// Require a clean boundary (whitespace or colon) right before the JSON payload.
	const prev = trimmed[start - 1];
	if (prev !== " " && prev !== "\t" && prev !== ":") return null;

	const value = tryParseContainer(trimmed.slice(start));
	if (!value) return null;

	return {
		prefix: trimmed.slice(0, start).trimEnd(),
		value,
		raw: trimmed.slice(start),
	};
}

export function summarizeJson(value: Record<string, unknown> | unknown[]): string {
	if (Array.isArray(value)) {
		return value.length === 1 ? "[1 item]" : `[${value.length} items]`;
	}
	const keys = Object.keys(value);
	if (keys.length === 0) return "{}";
	if (keys.length <= 3) return `{ ${keys.join(", ")} }`;
	return `{ ${keys.slice(0, 3).join(", ")}, … (${keys.length} keys) }`;
}
