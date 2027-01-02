<script lang="ts">
	import { LayersIcon } from "@hugeicons/core-free-icons";
	import QuickSettingMenu from "$lib/components/library/QuickSettingMenu.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { useModStorage } from "$lib/mods/modStorage.svelte";
	import { m } from "$lib/paraglide/messages";
	import { modStorageFormats, type Instance, type ModStorageFormat } from "$lib/types/instance";

	let { instance, isRunning }: { instance: Instance; isRunning: boolean } = $props();

	const storage = useModStorage(
		() => instance,
		() => isRunning,
	);
</script>

{#snippet icon(_value: string, size: number)}
	{#if storage.migrating}
		<span class="loading loading-spinner loading-xs"></span>
	{:else}
		<Icon icon={LayersIcon} {size} />
	{/if}
{/snippet}

<QuickSettingMenu
	label={m.instance_mod_storage_title()}
	text={storage.active === "mixed"
		? m.instance_chip_storage_mixed()
		: storage.active.toUpperCase()}
	value={storage.active}
	options={modStorageFormats.map((value) => ({ value, ...storage.option(value) }))}
	{icon}
	rigid
	align="end"
	onselect={(value) => void storage.select(value as ModStorageFormat)}
/>
