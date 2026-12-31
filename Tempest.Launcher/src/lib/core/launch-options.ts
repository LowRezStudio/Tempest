import { updateInstance } from "$lib/stores/instance.svelte";
import type { AuthProvider, Instance, InstanceLaunchOptions } from "$lib/types/instance";

/**
 * Absent on instances made before the switch, and on those an older launcher made
 * with `-steam`/`-epic` in the arguments.
 * @param instance - The instance whose sign-in is read.
 * @returns The provider it signs in with.
 */
export const authProviderOf = (instance: Instance): AuthProvider => {
	const args = instance.launchOptions?.args ?? [];
	return (
		instance.launchOptions?.auth?.provider ??
		(args.includes("-epic") ? "epic" : args.includes("-steam") ? "steam" : "hirez")
	);
};

/**
 * The sign-in setting owns these two switches; a leftover copy would be passed twice.
 * @param args - Launch arguments.
 * @returns Them without the sign-in switches.
 */
export const withoutSignInArgs = (args: string[]): string[] =>
	args.filter((arg) => arg !== "-steam" && arg !== "-epic");

/**
 * Changes some of an instance's launch options and keeps the rest.
 * @param instance - The instance to change.
 * @param changes - The options to set.
 */
export function updateLaunchOptions(
	instance: Instance,
	changes: Partial<InstanceLaunchOptions>,
): void {
	const launchOptions = { ...instance.launchOptions, ...changes };
	// Older builds sign in themselves, so only 8.1 has the setting.
	if (instance.version === "8.1") {
		launchOptions.auth ??= { provider: authProviderOf(instance) };
		launchOptions.args = withoutSignInArgs(launchOptions.args ?? []);
	}
	updateInstance(instance.id, { launchOptions });
}
