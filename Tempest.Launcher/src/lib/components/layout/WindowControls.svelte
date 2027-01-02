<script lang="ts">
	import { m } from "$lib/paraglide/messages";
	import { invoke, platform } from "$lib/platform/api";

	const { maximized = false }: { maximized?: boolean } = $props();

	const os = platform();
	const isWin = os === "windows";
	const isLinux = os === "linux";
</script>

{#if isWin}
	<div class="titlebar-no-drag ml-2 flex h-full shrink-0 items-stretch">
		<button
			type="button"
			class="hover:bg-base-content/10 active:bg-base-content/15 flex h-full w-11 items-center justify-center transition-colors"
			aria-label={m.window_minimize()}
			onclick={() => void invoke("window:minimize")}
		>
			<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
				<path d="M0 5h10" stroke="currentColor" stroke-width="1" />
			</svg>
		</button>
		<button
			type="button"
			class="hover:bg-base-content/10 active:bg-base-content/15 flex h-full w-11 items-center justify-center transition-colors"
			aria-label={maximized ? m.window_restore() : m.window_maximize()}
			onclick={() => void invoke("window:toggle-maximize")}
		>
			{#if maximized}
				<svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
					<path d="M2.5 2.5v-1.5h6.5v6.5h-1.5" stroke="currentColor" stroke-width="1" />
					<rect
						x="1"
						y="2.5"
						width="6.5"
						height="6.5"
						stroke="currentColor"
						stroke-width="1"
					/>
				</svg>
			{:else}
				<svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
					<rect x="1" y="1" width="8" height="8" stroke="currentColor" stroke-width="1" />
				</svg>
			{/if}
		</button>
		<button
			type="button"
			class="flex h-full w-11 items-center justify-center transition-colors hover:bg-[#e81123] hover:text-white active:bg-[#c50f1f]"
			aria-label={m.window_close()}
			onclick={() => void invoke("window:close")}
		>
			<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
				<path d="M1 1l8 8M9 1l-8 8" stroke="currentColor" stroke-width="1" />
			</svg>
		</button>
	</div>
{:else if isLinux}
	<div class="titlebar-no-drag ml-1 flex shrink-0 items-center gap-1">
		<button
			type="button"
			class="btn btn-ghost btn-xs btn-circle size-7"
			aria-label={m.window_minimize()}
			onclick={() => void invoke("window:minimize")}
		>
			<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
				<path
					d="M1.5 6.5h7"
					stroke="currentColor"
					stroke-width="1.4"
					stroke-linecap="round"
				/>
			</svg>
		</button>
		<button
			type="button"
			class="btn btn-ghost btn-xs btn-circle size-7"
			aria-label={maximized ? m.window_restore() : m.window_maximize()}
			onclick={() => void invoke("window:toggle-maximize")}
		>
			{#if maximized}
				<svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
					<path
						d="M3 3V1.5h5.5V7H7"
						stroke="currentColor"
						stroke-width="1.2"
						stroke-linejoin="round"
					/>
					<rect
						x="1.5"
						y="3"
						width="5.5"
						height="5.5"
						rx="0.5"
						stroke="currentColor"
						stroke-width="1.2"
					/>
				</svg>
			{:else}
				<svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
					<rect
						x="1.75"
						y="1.75"
						width="6.5"
						height="6.5"
						rx="0.75"
						stroke="currentColor"
						stroke-width="1.3"
					/>
				</svg>
			{/if}
		</button>
		<button
			type="button"
			class="btn btn-ghost btn-xs btn-circle hover:bg-error/20 hover:text-error size-7"
			aria-label={m.window_close()}
			onclick={() => void invoke("window:close")}
		>
			<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
				<path
					d="M2 2l6 6M8 2l-6 6"
					stroke="currentColor"
					stroke-width="1.4"
					stroke-linecap="round"
				/>
			</svg>
		</button>
	</div>
{/if}
