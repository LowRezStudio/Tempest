<script lang="ts">
	import { Tabs } from "bits-ui";
	import ModFileTree from "$lib/components/mods/ModFileTree.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import { m } from "$lib/paraglide/messages";
	import { renderUntrustedMarkdown } from "$lib/utils/markdown";
	import type { ModRecord } from "$lib/core/mods";

	interface Props {
		mod: ModRecord | null;
		open?: boolean;
		instancePath?: string;
	}

	let { mod, open = $bindable(false), instancePath }: Props = $props();

	let tab = $state<"details" | "readme" | "files" | "delta-edits" | "lua-scripts">("details");

	$effect(() => {
		if (open) tab = "details";
	});

	let isReadmeMarkdown = $derived(mod?.Readme ? mod.Readme.toLowerCase().endsWith(".md") : false);

	let readmeContent = $derived(
		mod?.ReadmeContent && isReadmeMarkdown ? renderUntrustedMarkdown(mod.ReadmeContent) : "",
	);

	let deltaPaths = $derived(
		(mod?.DeltaFiles ?? []).map((file) => {
			const normalized = file.replaceAll("\\", "/");
			const base = instancePath?.replaceAll("\\", "/").replace(/\/$/, "");
			if (!base || !normalized.toLowerCase().startsWith(`${base.toLowerCase()}/`)) {
				return normalized;
			}
			return normalized.slice(base.length + 1);
		}),
	);
	let luaRoot = $derived(
		mod
			? mod.StorePath
				? mod.StorePath.replaceAll("\\", "/")
				: `.tempest/v2/mods/${mod.Id}`
			: "",
	);
	let luaPaths = $derived(
		mod ? (mod.LuaFiles ?? []).map((file) => `${luaRoot}/${file.replaceAll("\\", "/")}`) : [],
	);
</script>

<Modal bind:open title={mod?.Name || m.mod_details_title()} class="max-w-2xl">
	<div class="space-y-4">
		{#if mod}
			<Tabs.Root bind:value={tab}>
				<Tabs.List class="tabs tabs-box bg-base-200 rounded-box p-1">
					<Tabs.Trigger
						value="details"
						class="tab data-[state=active]:tab-active rounded-lg transition-all"
					>
						{m.mod_details_tab_details()}
					</Tabs.Trigger>
					<Tabs.Trigger
						value="readme"
						class="tab data-[state=active]:tab-active rounded-lg transition-all"
					>
						{m.mod_details_tab_readme()}
					</Tabs.Trigger>
					{#if (mod.InstalledFiles?.length ?? 0) > 0}
						<Tabs.Trigger
							value="files"
							class="tab data-[state=active]:tab-active rounded-lg transition-all"
						>
							{m.mod_details_tab_files({ count: mod.InstalledFiles.length })}
						</Tabs.Trigger>
					{/if}
					{#if deltaPaths.length > 0}
						<Tabs.Trigger
							value="delta-edits"
							class="tab data-[state=active]:tab-active rounded-lg transition-all"
						>
							{m.mod_details_tab_delta_edits({ count: deltaPaths.length })}
						</Tabs.Trigger>
					{/if}
					{#if luaPaths.length > 0}
						<Tabs.Trigger
							value="lua-scripts"
							class="tab data-[state=active]:tab-active rounded-lg transition-all"
						>
							{m.mod_details_tab_lua_scripts({ count: luaPaths.length })}
						</Tabs.Trigger>
					{/if}
				</Tabs.List>
			</Tabs.Root>

			<div class="mt-4 flex h-[480px] flex-col justify-start overflow-hidden">
				{#if tab === "details"}
					<div class="flex h-full flex-col space-y-4 overflow-hidden">
						<div class="stats bg-base-200 w-full shrink-0">
							<div class="stat">
								<div class="stat-title text-xs opacity-75">
									{m.common_version()}
								</div>
								<div
									class="stat-value text-primary font-mono text-sm font-semibold"
								>
									{mod.Version}
								</div>
							</div>
							<div class="stat">
								<div class="stat-title text-xs opacity-75">
									{m.mod_details_format_kind()}
								</div>
								<div class="stat-value text-sm font-semibold">
									{mod.Kind}
								</div>
							</div>
						</div>

						<div
							class="bg-base-200 rounded-box flex flex-1 flex-col gap-2 overflow-hidden p-4"
						>
							<span class="text-xs font-semibold tracking-wider uppercase opacity-70"
								>{m.mod_details_authors()}</span
							>
							<div class="flex-1 space-y-2 overflow-y-auto pr-1">
								{#if mod.Authors && mod.Authors.length > 0}
									{#each mod.Authors as author}
										{#if author.Link}
											<a
												href={author.Link}
												target="_blank"
												rel="noopener noreferrer"
												class="bg-base-200/50 hover:bg-base-300 hover:border-primary/10 block flex cursor-pointer flex-col gap-1 rounded-xl border border-transparent p-3 text-left transition-all"
											>
												<h4 class="truncate text-sm font-bold">
													{author.Name}
												</h4>
												<span
													class="text-primary block truncate text-xs hover:underline"
												>
													{author.Link}
												</span>
											</a>
										{:else}
											<div
												class="bg-base-200/50 flex flex-col gap-1 rounded-xl p-3"
											>
												<h4 class="truncate text-sm font-bold">
													{author.Name}
												</h4>
											</div>
										{/if}
									{/each}
								{:else}
									<div class="bg-base-200/50 flex flex-col gap-1 rounded-xl p-3">
										<h4 class="truncate text-sm font-bold">
											{mod.Author || m.common_unknown()}
										</h4>
									</div>
								{/if}
							</div>
						</div>
					</div>
				{:else if tab === "readme"}
					<div
						class="bg-base-200 rounded-box h-full overflow-x-hidden overflow-y-auto p-3 pr-3 break-words"
					>
						{#if mod.ReadmeContent}
							{#if isReadmeMarkdown}
								<article
									class="prose prose-sm text-base-content max-w-full"
									style="--tw-prose-body: currentColor; --tw-prose-headings: currentColor; --tw-prose-bold: currentColor; --tw-prose-bullets: currentColor; --tw-prose-quotes: currentColor; --tw-prose-links: currentColor; --tw-prose-code: currentColor;"
								>
									{@html readmeContent}
								</article>
							{:else}
								<div
									class="bg-base-200/40 border-base-300 text-base-content rounded-xl border p-5 font-mono text-xs whitespace-pre-wrap opacity-80"
								>
									{mod.ReadmeContent}
								</div>
							{/if}
						{:else}
							<p class="py-12 text-center italic opacity-50">
								{m.mod_details_no_readme()}
							</p>
						{/if}
					</div>
				{:else if tab === "delta-edits"}
					<div class="h-full overflow-hidden">
						<ModFileTree
							files={deltaPaths}
							basePath={instancePath}
							modId={mod.Id}
							storePath={mod.StorePath}
							ownedFiles={deltaPaths}
						/>
					</div>
				{:else if tab === "lua-scripts"}
					<div class="h-full overflow-hidden">
						<ModFileTree
							files={luaPaths}
							basePath={instancePath}
							displayBasePath={luaRoot}
							modId={mod.Id}
							storePath={mod.StorePath}
							ownedFiles={luaPaths}
						/>
					</div>
				{:else if tab === "files"}
					<div class="flex h-full flex-col justify-start overflow-hidden">
						<ModFileTree
							files={mod.InstalledFiles}
							basePath={instancePath}
							modId={mod.Id}
							storePath={mod.StorePath}
							ownedFiles={mod.OwnedFiles}
						/>
					</div>
				{/if}
			</div>
		{/if}
	</div>
</Modal>
