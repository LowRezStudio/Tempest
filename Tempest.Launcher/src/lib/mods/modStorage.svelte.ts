import { isInstanceMigrating } from "$lib/mods/launch.svelte";
import { m } from "$lib/paraglide/messages";
import { createMigrateModsMutation, createModsQuery } from "$lib/queries/mods";
import { sharesGameFolder, updateInstance } from "$lib/stores/instance.svelte";
import { addToast } from "$lib/stores/ui.svelte";
import type { Instance, ModStorageFormat } from "$lib/types/instance";

const labels: Record<ModStorageFormat, { title: () => string; hint: () => string }> = {
	v3: { title: m.instance_mod_storage_v3, hint: m.instance_mod_storage_v3_hint },
	v2: { title: m.instance_mod_storage_v2, hint: m.instance_mod_storage_v2_hint },
};

/**
 * How an instance's mods are stored, and switching it, which moves the mods it has.
 * Call it while a component initializes.
 * @param instance - The instance.
 * @param isRunning - Whether its game runs, which holds the mods in place.
 * @returns The current format and what changes it.
 */
export function useModStorage(instance: () => Instance, isRunning: () => boolean) {
	const query = createModsQuery(() => instance().path);
	const migrate = createMigrateModsMutation();

	const mods = $derived(query.data ?? []);
	const v2Count = $derived(mods.filter((mod) => mod.Kind === "V2" && mod.Loader !== "V3").length);
	const v3Count = $derived(mods.filter((mod) => mod.Loader === "V3").length);
	const active = $derived.by((): ModStorageFormat | "mixed" => {
		if (v2Count > 0 && v3Count > 0) return "mixed";
		if (v3Count > 0) return "v3";
		if (v2Count > 0) return "v2";
		return instance().modStorageFormat ?? "v3";
	});
	const migrating = $derived(isInstanceMigrating(instance().path));
	const held = $derived(migrating || isRunning() || instance().state.type !== "prepared");

	return {
		get active() {
			return active;
		},
		get migrating() {
			return migrating;
		},
		/**
		 * @param format - A storage format.
		 * @returns How to show it as a choice.
		 */
		option(format: ModStorageFormat) {
			const blocked = format === "v2" && sharesGameFolder(instance().path);
			return {
				title: labels[format].title(),
				hint: blocked ? m.instance_mod_storage_v2_shared() : labels[format].hint(),
				disabled: held || blocked,
			};
		},
		/**
		 * @param format - The format to store the mods in from now on.
		 */
		async select(format: ModStorageFormat) {
			if (held) return;
			const { id, path, modStorageFormat } = instance();
			const count = format === "v3" ? v2Count : v3Count;
			if (count === 0) {
				if (modStorageFormat !== format) updateInstance(id, { modStorageFormat: format });
				return;
			}
			try {
				const res = await migrate.mutateAsync({ gamePath: path, count, to: format });
				addToast({ message: res.Message, tone: "success" });
			} catch (error) {
				const message = error instanceof Error ? error.message : String(error);
				addToast({ message, tone: "error", duration: 0 });
			}
		},
	};
}
