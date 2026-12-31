import { addInstance } from "$lib/stores/instance.svelte";
import { appendProcessLogs } from "$lib/stores/processes.svelte";
import { createCommand } from "./command";
import type { Instance } from "$lib/types/instance";

async function runInstanceCommand(...args: string[]) {
	appendProcessLogs([`Running command: tempest ${args.join(" ")}`], false, "mods");
	const result = await createCommand(args).execute();
	appendProcessLogs(result.stdout.split("\n").filter(Boolean), false, "mods");
	appendProcessLogs(result.stderr.split("\n").filter(Boolean), true, "mods");
	return result;
}

// Changing commands answer in JSON, also when they fail.
async function changeInstances(...args: string[]): Promise<string> {
	const { stdout, stderr } = await runInstanceCommand(...args, "--json");
	let result: { Success: boolean; Message: string; Path: string };
	try {
		result = JSON.parse(stdout);
	} catch {
		throw new Error(stderr.trim() || stdout.trim());
	}
	if (!result.Success) throw new Error(result.Message);
	return result.Path;
}

/**
 * Adds an instance to the library that plays from the same game folder as another one.
 * @param source - The instance whose settings it starts with.
 * @param label - Its name.
 * @param path - Its own path, from `tempest instance`.
 * @param loginServerId - Its login server.
 * @returns The new instance.
 */
export function addDuplicate(
	source: Instance,
	label: string,
	path: string,
	loginServerId = source.launchOptions.loginServerId,
): Instance {
	const instance: Instance = {
		...source,
		id: crypto.randomUUID(),
		label,
		path,
		launchOptions: { ...source.launchOptions, loginServerId },
		// A download is for every instance of the folder, a setup only for the one it runs on.
		state: source.state.type === "setup" ? { type: "prepared" } : source.state,
		color: undefined,
		lastPlayedAt: undefined,
		modStorageFormat: "v3",
	};
	addInstance(instance);
	return instance;
}

/**
 * Makes another instance of the same game folder, with its own mods and settings.
 * @param source - The instance whose settings it starts with.
 * @param label - Its name.
 * @param options - What else it starts with.
 * @param options.copyMods - Whether it starts with the mods of `source`, or without any.
 * @param options.loginServerId - Its login server; the one of `source` when left out.
 * @returns The new instance.
 */
export async function duplicateInstance(
	source: Instance,
	label: string,
	{ copyMods = true, loginServerId }: { copyMods?: boolean; loginServerId?: string } = {},
): Promise<Instance> {
	const path = await changeInstances(
		"instance",
		"add",
		source.path,
		...(copyMods ? [] : ["--empty"]),
	);
	return addDuplicate(source, label, path, loginServerId);
}

/**
 * Deletes what `duplicateInstance` made on disk; the game folder stays.
 * @param instance - The instance to delete it of.
 */
export const removeDuplicate = async (instance: Instance): Promise<void> => {
	await changeInstances("instance", "remove", instance.path);
};

/**
 * The instances `duplicateInstance` made in a game folder, whether they are in the library or not.
 * @param gameFolder - The game folder.
 * @returns Their paths.
 */
export const listDuplicates = async (gameFolder: string): Promise<string[]> => {
	const { stdout } = await runInstanceCommand("instance", "list", gameFolder);
	return stdout
		.split("\n")
		.map((line) => line.trim())
		.filter(Boolean);
};
