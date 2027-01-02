<script lang="ts">
	import { CloudDownloadIcon, FolderOpenIcon } from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { m } from "$lib/paraglide/messages";
	import { openInstanceWizard } from "$lib/stores/ui.svelte";

	interface Props {
		/** The instance wizard's tab it opens */
		tab: "download" | "folder";
		/** A bordered tile of its own, or a row inside a list's card */
		look?: "tile" | "row";
	}

	let { tab, look = "tile" }: Props = $props();

	const options = {
		download: {
			icon: CloudDownloadIcon,
			title: m.library_download_patch,
			hint: m.library_download_patch_hint,
		},
		folder: {
			icon: FolderOpenIcon,
			title: m.library_import_folder,
			hint: m.library_import_folder_hint,
		},
	};
	const { icon, title, hint } = $derived(options[tab]);
</script>

<!-- One way to add an instance, like the mod website's kind tiles -->
<button
	type="button"
	class={[
		"flex cursor-pointer items-start gap-3 text-left text-sm transition-colors",
		look === "tile"
			? "bg-base-100/50 border-base-300 hover:border-primary/60 rounded-field border p-3"
			: "hover:bg-base-300/40 w-full p-4",
	]}
	onclick={() => openInstanceWizard(tab)}
>
	<Icon {icon} size={16} class="text-primary mt-0.5 shrink-0" />
	<span class="min-w-0">
		<span class="block font-semibold">{title()}</span>
		<span class="text-base-content/60 block text-xs">{hint()}</span>
	</span>
</button>
