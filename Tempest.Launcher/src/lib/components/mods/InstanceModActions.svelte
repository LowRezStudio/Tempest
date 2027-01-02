<script lang="ts">
	import { SearchIcon } from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { m } from "$lib/paraglide/messages";

	let { query = $bindable() }: { query: string } = $props();

	let searchInput = $state<HTMLInputElement | null>(null);

	function onWindowKey(e: KeyboardEvent) {
		if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f" && searchInput) {
			e.preventDefault();
			searchInput.focus();
			searchInput.select();
		}
	}

	function onSearchKey(e: KeyboardEvent) {
		if (e.key === "Escape" && query) {
			e.preventDefault();
			query = "";
		}
	}
</script>

<svelte:window onkeydown={onWindowKey} />

<label class="input input-sm w-56">
	<Icon icon={SearchIcon} size={14} class="opacity-50" />
	<input
		type="search"
		class="grow"
		placeholder={m.mods_search_placeholder()}
		aria-label={m.common_search()}
		bind:this={searchInput}
		bind:value={query}
		onkeydown={onSearchKey}
	/>
</label>
