<script lang="ts">
	import { ListXIcon, PackageXIcon, TrashIcon } from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import { m } from "$lib/paraglide/messages";
	import { instancesSharing } from "$lib/stores/instance.svelte";
	import { isAddedInstance } from "$lib/utils/gameFolder";
	import type { Instance } from "$lib/types/instance";

	export type DeleteMode = "library" | "library_mods" | "delete";

	interface Props {
		open: boolean;
		instance?: Instance;
		onconfirm: (mode: DeleteMode) => Promise<void> | void;
	}

	let { open = $bindable(), instance, onconfirm }: Props = $props();

	const instanceName = $derived(instance?.label ?? "");
	const others = $derived(
		instance ? instancesSharing(instance.path).filter((i) => i.id !== instance.id) : [],
	);
	// Nothing would lead back to the mods of an added instance, so they always go with it.
	const added = $derived(!!instance && isAddedInstance(instance.path));

	const options = $derived([
		...(added
			? []
			: [
					{
						mode: "library" as const,
						icon: ListXIcon,
						title: m.delete_option_library(),
						hint: m.delete_option_library_hint(),
					},
				]),
		{
			mode: "library_mods" as const,
			icon: PackageXIcon,
			title: m.delete_option_library_mods(),
			hint:
				others.length > 0
					? m.delete_option_library_mods_shared()
					: m.delete_option_library_mods_hint(),
		},
		{
			mode: "delete" as const,
			icon: TrashIcon,
			title: m.delete_option_delete(),
			hint:
				others.length > 0
					? m.delete_option_delete_shared({
							names: others.map((i) => i.label).join(", "),
						})
					: m.delete_option_delete_hint(),
			disabled: others.length > 0,
		},
	]);

	let selected = $state<DeleteMode>("library");
	let typed = $state("");
	let isDeleting = $state(false);
	// Deleting the game files only goes ahead once the name is typed, like removing a mod on the website.
	const ready = $derived(selected !== "delete" || typed.trim() === instanceName.trim());

	async function handleConfirm() {
		if (!ready || isDeleting) return;
		isDeleting = true;
		try {
			await onconfirm(selected);
		} finally {
			isDeleting = false;
			open = false;
		}
	}

	$effect(() => {
		if (open) {
			selected = added ? "library_mods" : "library";
			typed = "";
			isDeleting = false;
		}
	});
</script>

<Modal
	bind:open
	title={m.delete_title_named({ name: instanceName })}
	class="max-w-md"
	onsubmit={handleConfirm}
>
	<div class="flex flex-col gap-2">
		{#each options as o (o.mode)}
			{@const active = selected === o.mode}
			{@const danger = o.mode === "delete"}
			<label
				class={[
					"bg-base-100 rounded-field flex items-center gap-3 border p-3 transition-colors",
					o.disabled ? "opacity-60" : "cursor-pointer",
					active
						? danger
							? "border-error ring-error/20 ring-2"
							: "border-primary ring-primary/20 ring-2"
						: ["border-base-300", !o.disabled && "hover:border-primary/50"],
				]}
			>
				<span
					class={[
						"flex size-8 shrink-0 items-center justify-center rounded-full transition-colors",
						active
							? danger
								? "bg-error/15 text-error"
								: "bg-primary/15 text-primary"
							: "bg-base-300 text-base-content/60",
					]}><Icon icon={o.icon} size={16} /></span
				>
				<span class="min-w-0 flex-1">
					<span class={["block text-sm font-medium", danger && "text-error"]}
						>{o.title}</span
					>
					<span class="text-base-content/60 block text-xs">{o.hint}</span>
				</span>
				<input
					type="radio"
					name="delete-mode"
					class={["radio radio-sm shrink-0", danger ? "radio-error" : "radio-primary"]}
					bind:group={selected}
					value={o.mode}
					disabled={isDeleting || o.disabled}
				/>
			</label>
		{/each}
	</div>

	{#if selected === "delete"}
		<label class="mt-4 flex flex-col gap-1.5 text-sm">
			<span>{m.delete_type_name()}</span>
			<input
				type="text"
				class="input input-sm w-full"
				bind:value={typed}
				placeholder={instanceName}
				autocomplete="off"
				spellcheck="false"
				disabled={isDeleting}
			/>
		</label>
	{/if}

	{#snippet actions()}
		<button
			class="btn btn-ghost btn-sm"
			type="button"
			onclick={() => (open = false)}
			disabled={isDeleting}
		>
			{m.common_cancel()}
		</button>
		<button class="btn btn-error btn-sm" type="submit" disabled={isDeleting || !ready}>
			{#if isDeleting}
				<span class="loading loading-spinner loading-xs"></span>
				{m.common_deleting()}
			{:else}
				<Icon icon={TrashIcon} size={14} />
				{selected === "delete" ? m.common_delete() : m.common_remove()}
			{/if}
		</button>
	{/snippet}
</Modal>
