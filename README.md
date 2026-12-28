# Tempest

<img align="right" src="./Tempest.Launcher/electron/resources/icons/icon.png" height="150px" alt="the tempest logo, a thundercloud with a lightning bolt in the middle of it">

![Discord](https://img.shields.io/discord/1371416079158476820?style=social&logo=discord&link=https%3A%2F%2Fdiscord.gg%2FyZDuxAk4d9)

Tempest is a community-made launcher for paladins.
Capable of:

- Downloading and playing any patch of paladins released from 2016 to 2026
- Playing with mods

Learn more about Tempest and Paladins on our [wiki](https://docs.lowrezstudio.com/).

## Launcher

![Launcher Preview](./.github/assets/launcher.png)

## Contributing

If you want to contribute to the project, start by reading the [contributing guide](.github/CONTRIBUTING.md). If you have any questions, feel free to ask in our [Discord server](https://discord.gg/2FyZDuxAk4d9).

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

Signed: the Windows builds of the Tempest Launcher (the app, its installer and the `tempest`, `upk`, faststart and modloader files it ships) and of Tempest Studio Native, built from this repository by its [GitHub Actions release workflows](.github/workflows). Third-party files they include, such as SQLite's `e_sqlite3.dll`, are not signed with this certificate.

Team roles:

- Committers and reviewers: [Xiloe](https://github.com/Xiloe), [Kyiro](https://github.com/Kyiro)
- Approvers: [Xiloe](https://github.com/Xiloe), [Kyiro](https://github.com/Kyiro)

Changes from anyone else are reviewed by a committer before they are merged, and every signed release is approved by an approver.

## Privacy

Tempest collects no analytics. The launcher connects to:

- GitHub, to check for updates to itself and to the core mod;
- [tempest-cdn.online](https://tempest-cdn.online), to download the game versions you choose;
- the Tempest mod repository ([mods.lowrezstudio.com](https://mods.lowrezstudio.com)) when you browse or install mods, and cdn.lowrezstudio.com for the mod signing key lists;
- Epic Games, only if you sign in with your Epic account (see [Epic's privacy policy](https://www.epicgames.com/site/privacypolicy));
- the game servers you choose to play on.

When the game or launcher crashes, the launcher offers to send a crash report to the Tempest team (crash-reports.lowrezstudio.com). Nothing is sent unless you click Send, and the dialog lets you choose what the report includes (your note, system information, the crash dump). Tempest Studio Native only checks GitHub for its own updates and reads the mod repository when you publish or browse mods.

The launcher can be removed from Windows' "Installed apps" (it ships an uninstaller); Tempest Studio Native is a folder you can delete.
