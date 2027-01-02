<script lang="ts">
	import { ExternalLinkIcon } from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { m } from "$lib/paraglide/messages";
	import { wikiUrlOf } from "$lib/utils/versions";
	import PatchTimeline from "./PatchTimeline.svelte";
	import type { Patch } from "$lib/utils/versions";

	interface Props {
		/** Oldest first, as in versions.json */
		patches: Patch[];
		/** The picked patch's id */
		value: string;
	}

	let { patches, value = $bindable() }: Props = $props();

	const patch = $derived(patches.find((p) => p.id === value));

	const wikiUrl = $derived(wikiUrlOf(patch?.version));
</script>

<div class="flex flex-col gap-2">
	<div class="flex items-baseline justify-between gap-2">
		<span class="text-base-content/60 min-w-0 truncate text-xs">
			{m.wizard_game_version()}
			{#if patch}
				<span class="text-base-content ml-1">
					<span class="font-mono font-semibold">{patch.version}</span> · {patch.name}
				</span>
			{/if}
		</span>
		{#if wikiUrl}
			<a href={wikiUrl} class="link flex items-center gap-1 text-xs">
				{m.wizard_open_wiki()}
				<Icon icon={ExternalLinkIcon} size={10} />
			</a>
		{/if}
	</div>
	<PatchTimeline {patches} bind:value label={m.wizard_game_version()} />
</div>
