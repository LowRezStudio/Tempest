<script lang="ts">
	import { Alert02Icon, ShieldAlertIcon } from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import { createModMetaLookup } from "$lib/mods/modIcons.svelte";
	import { m } from "$lib/paraglide/messages";
	import ModAvatar from "./ModAvatar.svelte";

	interface Props {
		open: boolean;
		modName: string;
		signer: string;
		keyListOffline: boolean;
		/** From the mod repository: reviewed by moderators, only the signer's key is unvetted. */
		fromRepository?: boolean;
		gamePath?: string;
		modId?: string;
		modVersion?: string;
		modAuthor?: string;
		modIcon?: string | null;
		onconfirm: () => void;
		oncancel: () => void;
	}

	let {
		open = $bindable(false),
		modName,
		signer,
		keyListOffline,
		fromRepository = false,
		gamePath,
		modId,
		modVersion,
		modAuthor,
		modIcon,
		onconfirm,
		oncancel,
	}: Props = $props();

	const lookup = createModMetaLookup(
		() => gamePath ?? "",
		() => (modId ? [modId] : []),
		() => open,
	);

	const avatarSrc = $derived(lookup.iconOf(modId, modIcon));
	const author = $derived(lookup.authorOf(modId, modAuthor));

	function handleConfirm() {
		onconfirm();
		open = false;
	}

	function handleCancel() {
		oncancel();
		open = false;
	}
</script>

<Modal
	bind:open
	title={fromRepository ? m.unvetted_signer_title() : m.unverified_mod_title()}
	icon={ShieldAlertIcon}
	description={fromRepository ? m.unvetted_signer_heading() : m.unverified_mod_heading()}
	class="max-w-lg"
	onclose={handleCancel}
>
	<div class="space-y-4">
		<section
			data-panel
			class="bg-base-200 border-base-300 rounded-box flex flex-col gap-3 border p-3.5"
		>
			<div class="flex items-center gap-3">
				<ModAvatar src={avatarSrc} size={44} tone="warning" />
				<div class="min-w-0 flex-1">
					<p class="truncate text-sm font-bold" title={modName}>{modName}</p>
					{#if modVersion || author}
						<p class="text-base-content/60 mt-0.5 truncate text-xs">
							{#if modVersion}
								<span class="font-mono">v{modVersion}</span>
							{/if}
							{#if modVersion && author}
								<span class="mx-1.5 opacity-50">·</span>
							{/if}
							{#if author}
								<span>by {author}</span>
							{/if}
						</p>
					{/if}
				</div>
			</div>
			{#if signer}
				<div
					class="bg-base-100/80 border-base-300 rounded-field border px-3 py-2 font-mono text-xs break-all"
				>
					{m.unverified_mod_signer({ signer })}
				</div>
			{/if}
		</section>

		<p class="text-base-content/80 text-sm">
			{fromRepository
				? m.unvetted_signer_message({ name: modName })
				: m.unverified_mod_message({ name: modName })}
		</p>
		<p class="text-base-content/60 text-sm">
			{fromRepository ? m.unvetted_signer_warning() : m.unverified_mod_warning()}
		</p>
		{#if keyListOffline}
			<p
				class="bg-warning/10 border-warning/25 text-warning rounded-box border px-3.5 py-2.5 text-xs"
			>
				{m.unverified_mod_key_list_offline()}
			</p>
		{/if}
	</div>

	{#snippet actions()}
		<button type="button" class="btn btn-ghost btn-sm" onclick={handleCancel}>
			{m.common_cancel()}
		</button>
		<button
			class={["btn btn-sm", fromRepository ? "btn-warning" : "btn-error"]}
			type="button"
			onclick={handleConfirm}
		>
			<Icon icon={Alert02Icon} size={14} />
			{fromRepository ? m.unvetted_signer_btn() : m.unverified_mod_btn()}
		</button>
	{/snippet}
</Modal>
