const STORE = Symbol.for("tempest:singleton-effects");
type CleanupMap = Map<string, () => void>;

function getMap(): CleanupMap {
	const g = globalThis as Record<symbol, CleanupMap | undefined>;
	return (g[STORE] ??= new Map());
}

/**
 * Runs a `$effect.root` keyed globally on `globalThis`, unconditionally tearing down
 * any previous instance for the same key before mounting the new one (safe across Vite HMR).
 * @param key Unique identifier for this singleton effect.
 * @param fn Effect root body returning an optional cleanup function.
 * @returns Cleanup function suitable for `import.meta.hot?.dispose(...)`.
 */
export function registerSingletonEffect(key: string, fn: () => void | (() => void)): () => void {
	const map = getMap();
	map.get(key)?.();
	const dispose = $effect.root(fn);
	const cleanup = () => {
		if (map.get(key) === cleanup) map.delete(key);
		dispose();
	};
	map.set(key, cleanup);
	return cleanup;
}
