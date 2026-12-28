import { m } from "$lib/paraglide/messages";
import { addToast } from "$lib/stores/ui.svelte";
import type { Command } from "$lib/platform/api";

// The CLI prints `[mods-not-loaded] <reason>` when a launch leaves the V3 mods out.
const MARKER = /^\[mods-not-loaded\] (\S+)/;

/**
 * Warns when the game starts without the V3 mods that change its files.
 * @param command - The CLI's launch command.
 * @param isBlocked - Whether the antivirus dialog already explains it.
 */
export function watchModsNotLoaded(command: Command<string>, isBlocked: () => boolean): void {
	let buffer = "";
	command.stderr.on("data", (data) => {
		const lines = (buffer + data).split("\n");
		buffer = lines.pop() ?? "";
		for (const line of lines) {
			const reason = MARKER.exec(line)?.[1];
			if (!reason || isBlocked()) continue;
			addToast({
				title: m.mods_not_loaded_title(),
				message:
					reason === "missing"
						? m.mods_not_loaded_missing()
						: reason === "disabled"
							? m.mods_not_loaded_disabled()
							: m.mods_not_loaded_failed(),
				tone: "warning",
				duration: 0,
			});
		}
	});
}
