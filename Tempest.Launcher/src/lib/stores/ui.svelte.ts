import type { IconData } from "$lib/components/ui/Icon.svelte";

export const instanceWizardOpen = $state({ value: false });
/** The wizard tab the next opening starts on; reset to download when it closes. */
export const instanceWizardTab = $state({ value: "download" as "download" | "folder" });
/** Optional patch version (e.g. "8.1") to pre-select when opening the wizard. */
export const instanceWizardPatch = $state({ value: undefined as string | undefined });

export const openInstanceWizard = (
	tab: "download" | "folder" = "download",
	patchVersion?: string,
) => {
	instanceWizardTab.value = tab;
	instanceWizardPatch.value = patchVersion;
	instanceWizardOpen.value = true;
};

export type ToastTone = "info" | "success" | "warning" | "error" | "neutral";

export type ToastAction = {
	label: string;
	icon?: IconData;
	onclick: () => void;
};

export type Toast = {
	id: string;
	title?: string;
	message: string;
	tone: ToastTone;
	duration: number;
	dismissible: boolean;
	action?: ToastAction;
	/** Runs when dismissed or expired without triggering `action`. */
	onDismiss?: () => void;
	paused: boolean;
};

export type ToastInput = {
	title?: string;
	message: string;
	tone?: ToastTone;
	duration?: number;
	dismissible?: boolean;
	action?: ToastAction;
	onDismiss?: () => void;
};

type ToastTimer = {
	timeout?: ReturnType<typeof setTimeout>;
	remaining: number;
	startedAt: number;
};

const defaultToastDuration = 4500;
const toastTimers = new Map<string, ToastTimer>();

const createToastId = () =>
	globalThis.crypto?.randomUUID?.() ??
	`toast-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;

export const toasts = $state({ value: [] as Toast[] });

function scheduleTimer(id: string, duration: number) {
	const timeout = setTimeout(() => {
		removeToast(id);
	}, duration);
	toastTimers.set(id, { timeout, remaining: duration, startedAt: Date.now() });
}

export const addToast = (input: ToastInput) => {
	const id = createToastId();
	const duration = input.duration ?? defaultToastDuration;
	const toast: Toast = {
		id,
		title: input.title,
		message: input.message,
		tone: input.tone ?? "info",
		duration,
		dismissible: input.dismissible ?? true,
		action: input.action,
		onDismiss: input.onDismiss,
		paused: false,
	};

	toasts.value = [...toasts.value, toast];

	if (duration > 0) {
		scheduleTimer(id, duration);
	}

	return id;
};

export const pauseToast = (id: string) => {
	const timer = toastTimers.get(id);
	const toast = toasts.value.find((item) => item.id === id);
	if (!timer || !toast || toast.paused) return;
	if (timer.timeout) {
		clearTimeout(timer.timeout);
		timer.timeout = undefined;
	}
	timer.remaining = Math.max(0, timer.remaining - (Date.now() - timer.startedAt));
	toast.paused = true;
};

export const resumeToast = (id: string) => {
	const timer = toastTimers.get(id);
	const toast = toasts.value.find((item) => item.id === id);
	if (!timer || !toast || !toast.paused) return;
	if (timer.remaining <= 0) {
		removeToast(id);
		return;
	}
	toast.paused = false;
	scheduleTimer(id, timer.remaining);
};

export const triggerToastAction = (id: string) => {
	const toast = toasts.value.find((item) => item.id === id);
	if (!toast) return;
	const action = toast.action;
	removeToast(id, { silent: true });
	action?.onclick();
};

export const removeToast = (id: string, options?: { silent?: boolean }) => {
	const timer = toastTimers.get(id);
	if (timer) {
		if (timer.timeout) clearTimeout(timer.timeout);
		toastTimers.delete(id);
	}

	const toast = toasts.value.find((item) => item.id === id);
	if (!toast) return;

	toasts.value = toasts.value.filter((item) => item.id !== id);
	if (!options?.silent) {
		toast.onDismiss?.();
	}
};

export const clearToasts = () => {
	const remaining = toasts.value;
	for (const timer of toastTimers.values()) {
		if (timer.timeout) clearTimeout(timer.timeout);
	}
	toastTimers.clear();
	toasts.value = [];
	for (const toast of remaining) {
		toast.onDismiss?.();
	}
};
