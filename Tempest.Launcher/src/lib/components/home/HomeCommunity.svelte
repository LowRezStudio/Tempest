<script lang="ts">
	import {
		BookOpenIcon,
		CopyIcon,
		ExternalLinkIcon,
		LayoutGridIcon,
		MessageCircleIcon,
		SourceCodeIcon,
	} from "@hugeicons/core-free-icons";
	import ContextMenu from "$lib/components/ui/ContextMenu.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import Section from "$lib/components/ui/Section.svelte";
	import { m } from "$lib/paraglide/messages";
	import { openUrl } from "$lib/platform/api";
	import { repoBase } from "$lib/queries/repo";
	import { addToast } from "$lib/stores/ui.svelte";

	async function copyLink(url: string) {
		try {
			await navigator.clipboard.writeText(url);
			addToast({ message: m.common_copied(), tone: "success" });
		} catch {
			addToast({ message: m.common_copy_failed(), tone: "error" });
		}
	}

	const links = $derived([
		{
			icon: MessageCircleIcon,
			title: m.home_discord(),
			hint: m.home_discord_hint(),
			url: "https://discord.gg/yZDuxAk4d9",
		},
		{
			icon: LayoutGridIcon,
			title: m.home_mod_website(),
			hint: m.home_mod_website_hint(),
			url: repoBase(),
		},
		{
			icon: BookOpenIcon,
			title: m.home_docs(),
			hint: m.home_docs_hint(),
			url: "https://docs.lowrezstudio.com/",
		},
		{
			icon: SourceCodeIcon,
			title: m.home_github(),
			hint: m.home_github_hint(),
			url: "https://github.com/LowRezStudio/Tempest",
		},
	]);
</script>

<Section title={m.home_community()} class="flex flex-col">
	<div class="flex flex-col gap-2">
		{#each links as { icon, title, hint, url } (url)}
			<ContextMenu
				label={title}
				items={[
					{
						label: m.context_open_in_browser(),
						icon: ExternalLinkIcon,
						onselect: () => void openUrl(url),
					},
					{
						label: m.context_copy_link(),
						icon: CopyIcon,
						onselect: () => void copyLink(url),
					},
				]}
			>
				{#snippet children(menuProps)}
					<button
						{...menuProps}
						type="button"
						data-panel
						class="bg-base-200 border-base-300 hover:border-primary/60 rounded-field flex cursor-pointer items-center gap-3 border px-4 py-2.5 text-left text-sm transition-colors"
						onclick={() => openUrl(url)}
					>
						<Icon {icon} size={18} class="text-primary shrink-0" />
						<span class="min-w-0">
							<span class="block font-semibold">{title}</span>
							<span class="text-base-content/60 block truncate text-xs">{hint}</span>
						</span>
					</button>
				{/snippet}
			</ContextMenu>
		{/each}
	</div>
</Section>
