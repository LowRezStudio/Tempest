import { gameFolderOf, isAddedInstance, normalizePath } from "$lib/utils/gameFolder";
import { compareVersions } from "$lib/utils/version";
import { persistedState, persistedJSON, persistedMapState } from "./persisted.svelte";
import type { Instance } from "$lib/types/instance";

export const lastLaunchedInstanceId = persistedState<string | undefined>(
	"lastLaunchedInstanceId",
	undefined,
);
export const instanceMap = persistedMapState<Record<string, Instance>>("instances:", {});

// Migrate server selections stored by an earlier development build.
for (const instance of Object.values(instanceMap.value)) {
	const options = instance.launchOptions as Instance["launchOptions"] & { serverId?: string };
	if (!("serverId" in options)) continue;
	const nextOptions = {
		...options,
		loginServerId: options.loginServerId ?? options.serverId,
	} as typeof options;
	delete nextOptions.serverId;
	instanceMap.setKey(instance.id, { ...instance, launchOptions: nextOptions });
}

export const instanceOrder = persistedJSON<string[]>("instanceOrder", []);

export const lastLaunchedInstance = {
	get value() {
		const id = lastLaunchedInstanceId.value;
		return id ? instanceMap.value[id] : undefined;
	},
};

/**
 * Reorder a filtered list by the persisted user order, appending leftovers.
 * @param items - The items to order.
 * @param order - The persisted id order to follow.
 * @returns The items in the given order, with unlisted items appended.
 */
const applyOrder = <T extends Instance>(items: T[], order: readonly string[]) => {
	const byId = new Map(items.map((i) => [i.id, i]));
	const sorted: T[] = [];
	for (const id of order) {
		const item = byId.get(id);
		if (item) {
			sorted.push(item);
			byId.delete(id);
		}
	}
	for (const item of byId.values()) sorted.push(item);
	return sorted;
};

/** Prepared instances sorted by the user's sidebar order. */
export const preparedInstances = {
	get value() {
		const all = Object.values(instanceMap.value).filter(
			(i): i is Instance => !!i && i.state?.type === "prepared",
		);
		return applyOrder(all, instanceOrder.value);
	},
};

export const addInstance = (instance: Instance) => instanceMap.setKey(instance.id, instance);

/** All instances ordered by the user's (sidebar/library) order, leftovers appended. */
export const orderedInstances = {
	get value() {
		const all = Object.values(instanceMap.value).filter((i): i is Instance => !!i);
		return applyOrder(all, instanceOrder.value);
	},
};

/**
 * Every instance that plays from a game folder.
 * @param path - The folder, or the path of any instance of it.
 * @returns The instances, one that is only that folder included.
 */
export const instancesSharing = (path: string): Instance[] => {
	const folder = normalizePath(gameFolderOf(path));
	return orderedInstances.value.filter((i) => normalizePath(gameFolderOf(i.path)) === folder);
};

/**
 * Whether an instance has to leave its game folder's files alone, because others use them too.
 * That rules out V2 mods, which change them.
 * @param path - The instance's path.
 * @returns True when it is one of several, or was added next to another one.
 */
export const sharesGameFolder = (path: string): boolean =>
	isAddedInstance(path) || instancesSharing(path).length > 1;

/**
 * The instance a path belongs to.
 * @param path - Its path, or a game folder.
 * @returns The one with exactly that path, else the first that plays from it.
 */
export const instanceAt = (path: string): Instance | undefined => {
	const sharing = instancesSharing(path);
	return sharing.find((i) => normalizePath(i.path) === normalizePath(path)) ?? sharing[0];
};

// Another copy gets its own name too, and with it its own color.
export function freeLabel(label: string) {
	const taken = new Set(Object.values(instanceMap.value).map((i) => i?.label));
	let candidate = label;
	for (let n = 2; taken.has(candidate); n++) candidate = `${label} (${n})`;
	return candidate;
}

export const arrangements = ["patch", "patch-desc", "name"] as const;
export type Arrangement = (typeof arrangements)[number];

const arrangeBy: Record<Arrangement, (a: Instance, b: Instance) => number> = {
	patch: (a, b) => compareVersions(a.version, b.version),
	"patch-desc": (a, b) => compareVersions(b.version, a.version),
	name: (a, b) => a.label.localeCompare(b.label),
};

/**
 * Persist the user's instance order (library and sidebar) sorted by an arrangement.
 * @param by - The arrangement to sort by.
 */
export const arrangeInstances = (by: Arrangement) => {
	const sorted = [...orderedInstances.value].sort(arrangeBy[by]);
	setInstanceOrder(sorted.map((i) => i.id));
};

/** The arrangement the current order already follows, if any. */
export const currentArrangement = {
	get value(): Arrangement | undefined {
		const all = orderedInstances.value;
		return arrangements.find((by) =>
			all.every((instance, i) => i === 0 || arrangeBy[by](all[i - 1]!, instance) <= 0),
		);
	},
};

export const updateInstance = (id: string, updates: Partial<Instance>) => {
	const current = instanceMap.get()[id];
	if (current) {
		instanceMap.setKey(id, { ...current, ...updates });
	}
};

export const removeInstance = (id: string) => instanceMap.setKey(id, undefined);

export const setInstanceOrder = (ids: string[]) => {
	instanceOrder.value = ids;
};
