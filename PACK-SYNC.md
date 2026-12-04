# Modpack sync (Progression)

This fork adds a **Modpack** card to the Downloads tab. It follows a modpack kept as Steam Workshop collections and proposes the changes your load order needs to match it. By default it follows The Progression Modpack's three collections, all by ferny:

| Collection | Workshop id |
| --- | --- |
| The Progression Modpack (1/3, called "Core" in #pack-updates) | `3521297585` |
| The Progression Content (2/3) | `3521319712` |
| The Progression Cosmetics (3/3) | `3637541646` |

If you don't use one of them, remove its id under **Set up**.

## What it does

- **Reads the collections.** It reads the collections, plus any collections nested inside them, through Steam's public API. No key is needed.
- **Compares against the last look.** Changes are sorted into three groups:
  - **Left the pack:** mods that were in the pack and are still in your list. These start ticked.
  - **New in the pack:** these start ticked.
  - **In the pack, not in your list:** these start unticked, since you may have switched them off on purpose.
- **Adds the author's notes from #pack-updates (optional).** Each change shows its note, plus a chip when the note says whether the change is safe mid-save. A change marked as not safe mid-save starts unticked.
- **Never touches your own mods.** Only mods that were in the pack are ever proposed for removal, so your own patch mods (ProgressionLoadGuard and the like) are safe.
- **Recognises every copy of a mod.** That includes a Workshop folder, a link to one in the game's Mods folder (as in a copy of the game outside Steam), a SteamCMD download, and a local copy that notes its id in `About/PublishedFileId.txt`.
- **Apply edits the list inside RimStack only.** Sort it, then press Save, as with any other edit. Undo works.
- **Never subscribes or downloads anything by itself.** New mods that aren't installed go on the **Download list**, where you choose what happens:
  - **Subscribe:** Steam downloads the mod into its Workshop folder. With a copy of the game outside Steam, link it into the game's Mods folder the way your other mods are linked.
  - **Download with SteamCMD:** the mod goes straight into the game's Mods folder.

  After that, the next look offers these mods again, ticked, so one more Apply puts them in your list.
- **Refuses to propose changes when Steam answers only partly.** This covers a collection Steam doesn't return, or a pack that has shrunk to less than half its size. In those cases it proposes nothing, so a Steam hiccup can't look like 500 removals.
- **Checks on its own.** It checks at startup and every 30 minutes after that. It skips a check while changes are waiting for your review, so your ticks aren't reset.

## How looks are remembered

- **First look.** With no earlier look, only changes announced on Discord in the past week are ticked. The pack as it stands is kept straight away, so later looks have something to compare with.
- **Nothing to decide.** A look with nothing to decide is kept by itself.
- **Apply.** Apply keeps the look you applied. Announcements you've already dealt with, whether ticked or not, only show their notes from then on. They never ask again.

## Discord setup (optional, about 5 minutes)

Discord only lets bots read channels in servers where the bot is a member. Using your own account login would break Discord's terms, so this needs a bot in a server you own:

1. **Make a server.** In Discord, create a private server for yourself.
2. **Follow the announcements.** In the Progression server, open #pack-updates and press **Follow**. Choose your server and a channel there, for example `#progression-updates`. From then on, every post is copied into that channel.
3. **Create a bot.** Go to https://discord.com/developers/applications and choose **New Application**. Open **Bot**, then **Reset Token**, and copy the token. On the same page, turn on **Message Content Intent**. Without it, Discord sends the bot empty messages.
4. **Invite the bot.** Open **OAuth2 → URL Generator**. Tick the scope `bot` and the permissions **View Channels** and **Read Message History**. Open the generated URL and add the bot to your server.
5. **Copy the channel id.** In Discord, go to Settings → Advanced and turn on **Developer Mode**. Then right-click your follow channel and choose **Copy Channel ID**.
6. **Enter the details in RimStack.** Go to Downloads → Modpack → **Set up**. Paste the channel id and the token, then press Save. The token is stored in Windows Credential Manager, not in a file.

Only posts copied after you follow the channel reach your server. Changes from before that still show up through the collection comparison, just without the author's notes.

The parser reads lines such as `➖ "Work History" has been removed from Core`, `➕ Dubs Paint Shop added to Content`, and `"X" was re-added to Core`, each followed by its Workshop link. A line without a link is treated as chat, not as a change.

## Copy of the game outside Steam

To point RimStack at your copy outside Steam, open **Settings** and set the game folder (for example `C:\Users\<you>\Desktop\RimWorld.v1.7.5000\RimWorld`). RimStack then reads that copy's Mods folder, including the links into Steam's Workshop folder. Leave the Workshop folder unset: the game outside Steam only loads what is in its Mods folder.

## Files

All of these are kept in RimStack's data folder:

- `pack-setup.json`: the collections and the channel id
- `pack.json`: the last look kept and the announcements already read
- `pack-pending.json`: mods you chose to add that are still downloading

## Windows build

`.github/workflows/fork-windows.yml` builds the installer and zip on every push to `progression-pack-sync`, and the run's **Artifacts** section holds them (`rimstack-windows`). The build publishes nothing. GitHub keeps Actions switched off on a new fork until you enable them in the fork's **Actions** tab.

RimStack's update notice still watches upstream's releases. Installing an upstream release replaces this fork's build and removes the Modpack card.
