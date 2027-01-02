<script lang="ts">
	import { PencilIcon, RotateCcwIcon } from "@hugeicons/core-free-icons";
	import { Popover } from "bits-ui";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { m } from "$lib/paraglide/messages";
	import { updateInstance } from "$lib/stores/instance.svelte";
	import { getInstanceColor } from "$lib/utils/color";
	import ColorSwatches from "./ColorSwatches.svelte";
	import type { Instance } from "$lib/types/instance";

	let { instance }: { instance: Instance } = $props();

	let draft = $state<string | null>(null);

	const color = $derived(getInstanceColor(instance));
	const defaultColor = $derived(getInstanceColor({ label: instance.label }));
	const setColor = (value: string) => updateInstance(instance.id, { color: value });

	function save() {
		const label = draft?.trim();
		draft = null;
		if (!label || label === instance.label) return;
		// The default color comes from the name; keep the one the instance is known by.
		updateInstance(instance.id, { label, color });
	}

	function focusAll(input: HTMLInputElement) {
		input.focus();
		input.select();
	}
</script>

<!-- The field takes the name's exact place and size, so nothing moves when it opens -->
<div class="-ml-1.5 flex min-w-0 items-center">
	<Popover.Root>
		<Popover.Trigger
			class="group flex size-7 shrink-0 cursor-pointer items-center justify-center"
			title={m.instance_change_color()}
			aria-label={m.instance_change_color()}
		>
			<span
				class="ring-base-content/25 group-hover:ring-base-content/60 group-data-[state=open]:ring-base-content/60 size-4 rounded-full ring-2 transition-shadow"
				style="background-color: {color};"
			></span>
		</Popover.Trigger>
		<Popover.Portal>
			<Popover.Content
				data-popover-menu
				class="bg-base-200 border-base-300 rounded-box popover-animate z-50 flex w-60 flex-col gap-2.5 border p-3 shadow-xl outline-none"
				align="start"
				sideOffset={6}
			>
				<div class="flex h-5 items-center justify-between">
					<span class="text-base-content/50 text-xs font-semibold"
						>{m.instance_color()}</span
					>
					{#if color !== defaultColor}
						<button
							type="button"
							class="btn btn-ghost btn-xs"
							onclick={() => setColor(defaultColor)}
						>
							<Icon icon={RotateCcwIcon} size={12} />
							{m.instance_reset_color()}
						</button>
					{/if}
				</div>
				<ColorSwatches bind:value={() => color, setColor} />
			</Popover.Content>
		</Popover.Portal>
	</Popover.Root>
	<h1 class="flex h-9 min-w-0 flex-1 text-3xl leading-9 font-bold tracking-tight">
		{#if draft === null}
			<button
				type="button"
				class="group rounded-field hover:bg-base-content/10 flex max-w-full min-w-0 cursor-text items-center gap-2 px-1.5"
				title={m.instance_rename()}
				onclick={() => (draft = instance.label)}
			>
				<span class="truncate">{instance.label}</span>
				<Icon
					icon={PencilIcon}
					size={16}
					class="shrink-0 opacity-0 transition-opacity group-hover:opacity-60 group-focus-visible:opacity-60"
				/>
			</button>
		{:else}
			<input
				type="text"
				class="rounded-field bg-base-100/80 ring-primary w-full max-w-lg min-w-0 px-1.5 ring-2 outline-none"
				aria-label={m.instance_name()}
				spellcheck="false"
				bind:value={draft}
				use:focusAll
				onblur={save}
				onkeydown={(event) => {
					if (event.isComposing) return;
					if (event.key === "Enter") save();
					else if (event.key === "Escape") draft = null;
				}}
			/>
		{/if}
	</h1>
</div>
