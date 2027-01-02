import { RotateCcwIcon } from "@hugeicons/core-free-icons";
import { SvelteMap } from "svelte/reactivity";
import { removeMod, type ModRecord } from "$lib/core/mods";
import { m } from "$lib/paraglide/messages";
import { getQueryClient } from "$lib/queries/client";
import { addToast, removeToast } from "$lib/stores/ui.svelte";

type PendingRemoval = {
	key: string;
	gamePath: string;
	mod: ModRecord;
	toastId: string;
	committed: boolean;
	commitPromise?: Promise<void>;
};

const UNDO_DURATION_MS = 6000;

const pending = new SvelteMap<string, PendingRemoval>();

const removalKey = (gamePath: string, modId: string) => `${gamePath}\0${modId}`;

export function isPendingModRemoval(gamePath: string, modId: string): boolean {
	return pending.has(removalKey(gamePath, modId));
}

function undoModRemoval(key: string): void {
	const entry = pending.get(key);
	if (!entry || entry.committed) return;
	pending.delete(key);
}

function commitModRemoval(key: string): Promise<void> {
	const entry = pending.get(key);
	if (!entry) return Promise.resolve();
	if (entry.committed && entry.commitPromise) return entry.commitPromise;

	entry.committed = true;
	const promise = (async () => {
		try {
			const res = await removeMod(entry.gamePath, entry.mod.Name);
			if (!res.Success) {
				throw new Error(res.Message || "Unknown error");
			}
			await getQueryClient()?.invalidateQueries({ queryKey: ["mods", entry.gamePath] });
			pending.delete(key);
		} catch (error) {
			pending.delete(key);
			addToast({
				message: `${entry.mod.Name}: ${error instanceof Error ? error.message : String(error)}`,
				tone: "error",
			});
		}
	})();
	entry.commitPromise = promise;
	return promise;
}

export function queueModRemoval(gamePath: string, mod: ModRecord): void {
	const key = removalKey(gamePath, mod.Id);
	if (pending.has(key)) return;

	const toastId = addToast({
		message: m.toast_mod_removed({ name: mod.Name }),
		tone: "neutral",
		duration: UNDO_DURATION_MS,
		action: {
			label: m.common_undo(),
			icon: RotateCcwIcon,
			onclick: () => undoModRemoval(key),
		},
		onDismiss: () => {
			void commitModRemoval(key);
		},
	});

	pending.set(key, {
		key,
		gamePath,
		mod,
		toastId,
		committed: false,
	});
}

export function cancelPendingModRemoval(gamePath: string, modId: string): boolean {
	const key = removalKey(gamePath, modId);
	const entry = pending.get(key);
	if (!entry || entry.committed) return false;
	removeToast(entry.toastId, { silent: true });
	pending.delete(key);
	return true;
}

export async function flushPendingModRemovals(gamePath?: string): Promise<void> {
	const entries = [...pending.values()].filter(
		(entry) => gamePath === undefined || entry.gamePath === gamePath,
	);
	if (entries.length === 0) return;
	for (const entry of entries) {
		if (!entry.committed) {
			removeToast(entry.toastId, { silent: true });
		}
	}
	await Promise.all(entries.map((entry) => commitModRemoval(entry.key)));
}
