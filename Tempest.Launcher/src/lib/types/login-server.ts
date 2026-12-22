import type { LoginServerDiscovery } from "$ipc/contract";

/** A login server saved for selection by any game instance. */
export type LoginServer = LoginServerDiscovery & {
	id: string;
	name: string;
	/** Built-in default servers (such as Rift) cannot be removed. */
	builtin?: boolean;
	/** Unix ms of the last successful discovery refresh. */
	lastRefreshedAt?: number;
};
