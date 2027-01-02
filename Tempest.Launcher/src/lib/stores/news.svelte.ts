import { persistedState } from "./persisted.svelte";

export const lastSeenNewsLink = persistedState<string>("lastSeenNewsLink", "");
export const lastSeenReleaseVersion = persistedState<string>("lastSeenReleaseVersion", "");
