<script lang="ts">
	import { Cancel01Icon } from "@hugeicons/core-free-icons";
	import { flip } from "svelte/animate";
	import { fly } from "svelte/transition";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { m } from "$lib/paraglide/messages";
	import {
		pauseToast,
		removeToast,
		resumeToast,
		toasts,
		triggerToastAction,
	} from "$lib/stores/ui.svelte";
	import type { ToastTone } from "$lib/stores/ui.svelte";

	const toastItems = $derived(toasts.value);

	const toneBars: Record<ToastTone, string> = {
		success: "bg-success",
		error: "bg-error",
		warning: "bg-warning",
		info: "bg-info",
		neutral: "bg-primary",
	};
</script>

<div
	class="pointer-events-none fixed right-4 bottom-4 z-50 flex w-[min(24rem,calc(100vw-2rem))] flex-col gap-2.5"
	aria-live="polite"
	aria-relevant="additions text"
>
	{#each toastItems as toast (toast.id)}
		{@const barClass = toneBars[toast.tone]}
		<div
			animate:flip={{ duration: 200 }}
			in:fly={{ y: 12, duration: 200 }}
			out:fly={{ x: 24, duration: 160 }}
		>
			<div
				data-popover-menu
				role={toast.tone === "error" ? "alert" : "status"}
				class="bg-base-200/95 border-base-content/10 text-base-content rounded-box pointer-events-auto relative flex items-center gap-3 overflow-hidden border px-3.5 py-3 shadow-xl backdrop-blur-md"
				onmouseenter={() => pauseToast(toast.id)}
				onmouseleave={() => resumeToast(toast.id)}
				onfocusin={() => pauseToast(toast.id)}
				onfocusout={() => resumeToast(toast.id)}
			>
				<div class="min-w-0 flex-1">
					{#if toast.title}
						<div class="truncate text-sm leading-snug font-semibold">{toast.title}</div>
					{/if}
					<div
						class={[
							"leading-snug break-words",
							toast.title
								? "text-base-content/70 mt-0.5 text-xs"
								: "text-sm font-medium",
						]}
					>
						{toast.message}
					</div>
				</div>

				<div class="flex shrink-0 items-center gap-1">
					{#if toast.action}
						<button
							type="button"
							class="btn btn-xs btn-primary gap-1 font-semibold"
							onclick={() => triggerToastAction(toast.id)}
						>
							{#if toast.action.icon}
								<Icon icon={toast.action.icon} size={13} />
							{/if}
							{toast.action.label}
						</button>
					{/if}
					{#if toast.dismissible !== false}
						<button
							type="button"
							class="btn btn-ghost btn-xs btn-square text-base-content/50 hover:text-base-content"
							onclick={() => removeToast(toast.id)}
							title={m.common_dismiss()}
							aria-label={m.common_dismiss()}
						>
							<Icon icon={Cancel01Icon} size={14} />
						</button>
					{/if}
				</div>

				{#if toast.duration > 0}
					<div
						class="bg-base-content/8 pointer-events-none absolute inset-x-0 bottom-0 h-[2px]"
					>
						<div
							class={["toast-progress h-full origin-left", barClass]}
							style:animation-duration={`${toast.duration}ms`}
							style:animation-play-state={toast.paused ? "paused" : "running"}
						></div>
					</div>
				{/if}
			</div>
		</div>
	{/each}
</div>

<style>
	@keyframes toast-shrink {
		from {
			transform: scaleX(1);
		}
		to {
			transform: scaleX(0);
		}
	}

	.toast-progress {
		animation-name: toast-shrink;
		animation-timing-function: linear;
		animation-fill-mode: forwards;
	}

	@media (prefers-reduced-motion: reduce) {
		.toast-progress {
			animation: none;
		}
	}
</style>
