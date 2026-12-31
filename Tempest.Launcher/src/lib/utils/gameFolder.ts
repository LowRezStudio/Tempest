// `tempest instance add` gives every further instance of a game folder a folder of its own in it.
const OWN_FOLDER = /[\\/]\.tempest[\\/]instances[\\/][^\\/]+$/;

/**
 * The game folder an instance plays from; several instances can have the same one.
 * @param path - The instance's path.
 * @returns The folder.
 */
export const gameFolderOf = (path: string) => path.replace(OWN_FOLDER, "");

/**
 * An instance's path once its game sits elsewhere; an added one keeps its own folder inside it.
 * @param path - The instance's path.
 * @param gameFolder - The other game folder.
 * @returns The path there, or an empty one without a folder.
 */
export const inGameFolder = (path: string, gameFolder: string) =>
	gameFolder && gameFolder + path.slice(gameFolderOf(path).length);

/**
 * Whether an instance was added to a game folder that already had one.
 * @param path - The instance's path.
 * @returns True for one that `tempest instance add` made.
 */
export const isAddedInstance = (path: string) => OWN_FOLDER.test(path);

/**
 * For comparing paths: one folder can be spelled in several ways.
 * @param path - A path.
 * @returns The same for every spelling.
 */
export const normalizePath = (path: string) =>
	path.trim().replaceAll("\\", "/").replace(/\/+$/, "").toLowerCase();
