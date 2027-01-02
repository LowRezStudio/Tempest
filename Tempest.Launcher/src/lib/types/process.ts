import type { Child, Command } from "$lib/platform/api";
import type { Instance } from "./instance";

export type LogLevel = "debug" | "info" | "warn" | "error";

export type Process = {
	status: "on" | "off" | "stopping";
	/** Window number within its instance, stable while other windows close. */
	sessionNumber: number;
	startedAt: number;
	child: Child;
	command: Command<string>;
	instance: Instance;
};

export type ProcessLog = {
	id: number;
	timestamp: number;
	level: LogLevel;
	line: string;
	error: boolean;
	source?: string;
	/** Display label for dynamic categories (e.g. a launched game instance name). */
	label?: string;
};
