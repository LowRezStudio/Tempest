<script lang="ts">
	import { ChevronDownIcon, FolderOpenIcon, FolderPenIcon } from "@hugeicons/core-free-icons";
	import { DropdownMenu } from "bits-ui";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { m } from "$lib/paraglide/messages";
	import { invoke, open as openDialog, openPath } from "$lib/platform/api";
	import { updateInstance } from "$lib/stores/instance.svelte";
	import { addToast } from "$lib/stores/ui.svelte";
	import { gameFolderOf, inGameFolder } from "$lib/utils/gameFolder";
	import { chipClass, keepsFocus } from "./QuickSettingMenu.svelte";
	import type { Instance, InstancePlatform } from "$lib/types/instance";

	let { instance, isRunning }: { instance: Instance; isRunning: boolean } = $props();

	const gameFolder = $derived(gameFolderOf(instance.path));
	const folderName = $derived(gameFolder.split(/[\\/]/).findLast(Boolean) ?? gameFolder);

	async function changeFolder() {
		const target = instance;
		const folder = await openDialog({
			directory: true,
			defaultPath: gameFolder,
			title: m.settings_select_instance_folder(),
		});
		if (!folder || folder === gameFolder) return;
		const platforms = await invoke("platforms:detect", { instancePath: folder }).catch(
			() => [] as InstancePlatform[],
		);
		if (platforms.length === 0) {
			addToast({ message: m.instance_change_folder_empty({ folder }), tone: "error" });
			return;
		}
		const platform = target.launchOptions.platform ?? "Win64";
		updateInstance(target.id, {
			path: inGameFolder(target.path, folder),
			launchOptions: {
				...target.launchOptions,
				platform: platforms.includes(platform) ? platform : platforms[0],
			},
		});
	}

	const itemClass =
		"rounded-field data-highlighted:bg-base-300 flex cursor-pointer items-center gap-2.5 px-2 py-1.5 text-sm outline-none data-disabled:cursor-default data-disabled:opacity-50";
</script>

<DropdownMenu.Root>
	<DropdownMenu.Trigger
		class={["group min-w-0", chipClass]}
		aria-label="{m.instance_installation_path()}: {gameFolder}"
		title={gameFolder}
		disabled={!instance.path}
	>
		<Icon icon={FolderOpenIcon} size={14} class="shrink-0 opacity-80" />
		<span class="max-w-48 truncate">{folderName}</span>
		<Icon
			icon={ChevronDownIcon}
			size={12}
			class="shrink-0 opacity-50 transition-transform group-data-[state=open]:rotate-180 @max-2xl:hidden"
		/>
	</DropdownMenu.Trigger>
	<DropdownMenu.Portal>
		<DropdownMenu.Content
			data-popover-menu
			class="bg-base-200 border-base-300 rounded-box popover-animate z-50 flex w-72 flex-col gap-0.5 border p-1.5 shadow-xl outline-none"
			align="end"
			sideOffset={6}
			preventScroll={false}
			onCloseAutoFocus={keepsFocus}
		>
			<span class="text-base-content/50 px-2 pt-1 text-xs font-semibold"
				>{m.instance_installation_path()}</span
			>
			<span class="text-base-content/70 px-2 pb-1.5 font-mono text-xs break-all"
				>{gameFolder}</span
			>
			<DropdownMenu.Item class={itemClass} onSelect={() => void openPath(gameFolder)}>
				<Icon icon={FolderOpenIcon} size={14} class="shrink-0 opacity-70" />
				{m.instancemenu_browse_folder()}
			</DropdownMenu.Item>
			<DropdownMenu.Item
				class={itemClass}
				disabled={isRunning || instance.state.type !== "prepared"}
				onSelect={changeFolder}
			>
				<Icon icon={FolderPenIcon} size={14} class="shrink-0 opacity-70" />
				{m.instance_change_folder()}
			</DropdownMenu.Item>
		</DropdownMenu.Content>
	</DropdownMenu.Portal>
</DropdownMenu.Root>
