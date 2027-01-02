import { goto } from "$app/navigation";
import { page } from "$app/state";
import { installModFiles } from "$lib/mods/installFile";
import { m } from "$lib/paraglide/messages";
import { invoke, listen, onDragDropEvent } from "$lib/platform/api";
import { getQueryClient } from "$lib/queries/client";
import { allInstances, instanceMap, preparedInstances } from "$lib/stores/instance.svelte";
import { addToast } from "$lib/stores/ui.svelte";
import { registerSingletonEffect } from "$lib/utils/singleton-effect.svelte";

/** Elements that take dropped mod files; dropped anywhere else, files are ignored. */
const MOD_DROP_ZONE = "[data-mod-drop]";

/** Files are being dragged over the window, so the drop zones show themselves */
export const isDraggingFiles = $state({ value: false });
export const showInstanceSelect = $state({ value: false });

let droppedFilePaths = $state<string[]>([]);

function startInstall(filePaths: string[], instance: any) {
	if (!instance || filePaths.length === 0) return;
	const onSingleInstanceHome =
		page.url.pathname === "/" &&
		allInstances.value.length === 1 &&
		allInstances.value[0].id === instance.id;
	if (!onSingleInstanceHome && page.url.pathname !== `/instance/${instance.id}`) {
		void goto(`/instance/${instance.id}`);
	}
	installModFiles(instance.path, filePaths)
		.then((installed) => {
			if (installed > 0) {
				void getQueryClient()?.invalidateQueries({ queryKey: ["mods", instance.path] });
			}
		})
		.catch((error: unknown) => {
			console.error("Mod install failed:", error);
			addToast({
				title: m.toast_installation_failed_title(),
				message:
					error instanceof Error ? error.message : m.toast_installation_failed_internal(),
				tone: "error",
			});
		});
}

// The instance whose page is open, when it is ready to take mods.
export function currentPreparedInstance() {
	const match = page.url.pathname.match(/^\/instance\/([^/]+)/);
	const inst = match ? instanceMap.value[match[1]] : undefined;
	return inst?.state?.type === "prepared" ? inst : undefined;
}

export function handleModFileDrop(filePaths: string[]) {
	const validPaths: string[] = [];
	let hadInvalid = false;

	for (const filePath of filePaths) {
		const ext = filePath.split(".").pop()?.toLowerCase();
		if (ext === "upk" || ext === "pck" || ext === "zip" || ext === "tempest") {
			validPaths.push(filePath);
		} else {
			hadInvalid = true;
		}
	}

	if (hadInvalid) {
		addToast({
			title: m.toast_unsupported_file_title(),
			message: m.toast_unsupported_file_message(),
			tone: "error",
		});
	}

	if (validPaths.length === 0) return;

	const inst = currentPreparedInstance();
	if (inst) {
		startInstall(validPaths, inst);
		return;
	}

	if (preparedInstances.value.length === 1) {
		startInstall(validPaths, preparedInstances.value[0]);
		return;
	}

	// More file-open events may arrive while the instance picker is already open.
	// Preserve every file so selecting an instance installs the complete batch.
	droppedFilePaths = [...droppedFilePaths, ...validPaths];
	showInstanceSelect.value = true;
}

async function importPendingOpenFiles() {
	try {
		const paths = await invoke("app:take-pending-open-files");
		if (paths.length > 0) handleModFileDrop(paths);
	} catch (error: unknown) {
		console.error("Failed to import pending open files:", error);
		addToast({
			title: m.toast_installation_failed_title(),
			message:
				error instanceof Error ? error.message : m.toast_installation_failed_internal(),
			tone: "error",
		});
	}
}

export function handleInstanceSelected(inst: any) {
	const filePaths = droppedFilePaths;
	droppedFilePaths = [];
	showInstanceSelect.value = false;
	startInstall(filePaths, inst);
}

const dispose = registerSingletonEffect("mod-drop", () => {
	let disposed = false;
	let unlistenDrop: (() => void) | undefined;
	let unlistenOpenFiles: (() => void) | undefined;
	void listen("open-mod-files", () => {
		void importPendingOpenFiles();
	}).then((fn) => {
		if (disposed) {
			fn();
			return;
		}
		unlistenOpenFiles = fn;
		void importPendingOpenFiles();
	});
	void onDragDropEvent((event) => {
		const inModDropZone = !!event.payload.target?.closest(MOD_DROP_ZONE);
		if (event.payload.type === "enter" || event.payload.type === "over") {
			isDraggingFiles.value = true;
			return inModDropZone;
		} else if (event.payload.type === "drop") {
			isDraggingFiles.value = false;
			const paths = event.payload.paths;
			if (paths && paths.length > 0 && inModDropZone) {
				handleModFileDrop(paths);
			}
		} else if (event.payload.type === "leave") {
			isDraggingFiles.value = false;
		}
	}).then((fn) => {
		if (disposed) {
			fn();
			return;
		}
		unlistenDrop = fn;
	});
	return () => {
		disposed = true;
		unlistenDrop?.();
		unlistenOpenFiles?.();
	};
});
import.meta.hot?.dispose(dispose);
