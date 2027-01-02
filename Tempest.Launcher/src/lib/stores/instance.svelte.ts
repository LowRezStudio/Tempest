import { gameFolderOf, isAddedInstance, normalizePath } from "$lib/utils/gameFolder";
import { compareVersions } from "$lib/utils/version";
import { persistedState, persistedMapState } from "./persisted.svelte";
import type { Instance } from "$lib/types/instance";

const byNewestPatch = (a: Instance, b: Instance) =>
	compareVersions(b.version, a.version) || a.label.localeCompare(b.label);

export const lastLaunchedInstanceId = persistedState<string | undefined>(
	"lastLaunchedInstanceId",
	undefined,
);
export const instanceMap = persistedMapState<Record<string, Instance>>("instances:", {});

// Migrate server selections and retired "setup" state stored by earlier builds.
for (const instance of Object.values(instanceMap.value)) {
	const options = instance.launchOptions as Instance["launchOptions"] & { serverId?: string };
	const hasLegacyServer = "serverId" in options;
	const hasLegacySetup = (instance.state as { type: string })?.type === "setup";
	if (!hasLegacyServer && !hasLegacySetup) continue;
	const nextOptions = hasLegacyServer
		? ({
				...options,
				loginServerId: options.loginServerId ?? options.serverId,
			} as typeof options)
		: options;
	if (hasLegacyServer) delete nextOptions.serverId;
	instanceMap.setKey(instance.id, {
		...instance,
		launchOptions: nextOptions,
		...(hasLegacySetup ? { state: { type: "prepared" } } : {}),
	});
}

export const lastLaunchedInstance = {
	get value() {
		const id = lastLaunchedInstanceId.value;
		return id ? instanceMap.value[id] : undefined;
	},
};

/** Prepared instances, newest patch first. */
export const preparedInstances = {
	get value() {
		return Object.values(instanceMap.value)
			.filter((i): i is Instance => !!i && i.state?.type === "prepared")
			.sort(byNewestPatch);
	},
};

export const addInstance = (instance: Instance) => instanceMap.setKey(instance.id, instance);

/** All instances, newest patch first. */
export const allInstances = {
	get value() {
		return Object.values(instanceMap.value)
			.filter((i): i is Instance => !!i)
			.sort(byNewestPatch);
	},
};

/**
 * Every instance that plays from a game folder.
 * @param path - The folder, or the path of any instance of it.
 * @returns The instances, one that is only that folder included.
 */
export const instancesSharing = (path: string): Instance[] => {
	const folder = normalizePath(gameFolderOf(path));
	return allInstances.value.filter((i) => normalizePath(gameFolderOf(i.path)) === folder);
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

export const updateInstance = (id: string, updates: Partial<Instance>) => {
	const current = instanceMap.get()[id];
	if (current) {
		instanceMap.setKey(id, { ...current, ...updates });
	}
};

export const removeInstance = (id: string) => instanceMap.setKey(id, undefined);
