// GamePlatform is the host-side union (electron/src/ipc/contract.ts); the
// const is validated against it at compile time so renderer and host can't
// drift apart.
import type { GamePlatform } from "$ipc/contract";

export type DownloadingState = {
	type: "downloading";
};
export type PausedState = {
	type: "paused";
};

export type PreparedState = {
	type: "prepared";
};

export type SetupState = {
	type: "setup";
};

export type InstanceState = DownloadingState | PausedState | SetupState | PreparedState;

export const instancePlatforms = ["Win64", "Win32"] as const satisfies readonly GamePlatform[];

export type InstancePlatform = (typeof instancePlatforms)[number];

export const modStorageFormats = ["v3", "v2"] as const;

export type ModStorageFormat = (typeof modStorageFormats)[number];

export type LaunchPreset = {
	id: string;
	title: string;
	args: string[];
};

export type InstanceLaunchOptions = {
	dllList: string[];
	args: string[];
	noDefaultArgs: boolean;
	log: boolean;
	platform?: InstancePlatform;
	presetId?: string;
	/** A saved login server; absent means the official Paladins service. */
	loginServerId?: string;
	/** How the game signs in; absent means Hi-Rez, the client's own login prompt. */
	auth?: InstanceAuth;
};

/** The client's sign-in method; Hi-Rez (the default) is the login it prompts for. */
export type AuthProvider = "steam" | "epic" | "hirez";

export type InstanceAuth = {
	provider: AuthProvider;
	/** An Epic account from Settings; absent uses the selected account there. */
	accountId?: string;
};

export type Instance = {
	id: string;
	label: string;
	version?: string;
	manifestId?: string;
	appId?: number;
	path: string;
	launchOptions: InstanceLaunchOptions;
	state: InstanceState;
	color?: string;
	/** Preferred mod storage format for this instance; absent defaults to V3. */
	modStorageFormat?: ModStorageFormat;
	/** Unix ms of the last launch; missing for instances not launched since it was tracked. */
	lastPlayedAt?: number;
};
