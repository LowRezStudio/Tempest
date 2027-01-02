// Instance data deletion lives host-side so the renderer never touches the
// filesystem directly.
import fs from "node:fs";
import { handle } from "./ipc/handle.js";

handle("instance:delete-data", async (_event, { instancePath }) => {
	try {
		await fs.promises.rm(instancePath, { recursive: true });
	} catch (error) {
		const message = error instanceof Error ? error.message : String(error);
		throw new Error(`failed to remove path ${instancePath}: ${message}`);
	}
});
