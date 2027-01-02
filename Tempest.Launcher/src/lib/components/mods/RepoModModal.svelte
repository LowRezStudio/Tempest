<script lang="ts">
	import Modal from "$lib/components/ui/Modal.svelte";
	import RepoModContent from "./RepoModContent.svelte";
	import type { ModRecord } from "$lib/core/mods";

	interface Props {
		open?: boolean;
		modId: string | null;
		gamePath?: string;
		patch?: string;
		installedVersion?: string;
		isRunning?: boolean;
		installedMod?: ModRecord;
		/** Set by whoever opens it, e.g. straight to the versions from a mod's version */
		tab?: "readme" | "versions" | "files" | "delta-edits" | "lua-scripts";
	}

	let {
		open = $bindable(false),
		modId = $bindable(),
		gamePath,
		patch,
		installedVersion,
		isRunning = false,
		installedMod,
		tab = $bindable("readme"),
	}: Props = $props();
</script>

<Modal
	bind:open
	class="flex! h-[85vh] w-[calc(100%-2rem)]! max-w-4xl! flex-col overflow-hidden! p-0!"
	closeClass="top-2.5 right-3 z-20 size-7! min-h-0! bg-base-100/70 hover:bg-base-100 border border-base-content/10 text-base-content/80 hover:text-base-content backdrop-blur-md transition-colors"
>
	<div class="min-h-0 flex-1 overflow-x-hidden overflow-y-auto">
		<RepoModContent
			active={open}
			bind:modId
			{gamePath}
			{patch}
			{installedVersion}
			{isRunning}
			{installedMod}
			bind:tab
			variant="modal"
		/>
	</div>
</Modal>
