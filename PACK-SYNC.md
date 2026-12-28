# Modpack sync (Progression)

To manage individual Workshop mods yourself, put their numeric Workshop IDs, one per
line, in `pack-manual.txt` beside `pack.json` in RimStack's data folder. On Windows
this is `%LOCALAPPDATA%\RimStack`. Each pack check leaves their active state and
subscription alone, including when a mod leaves and returns to the collection.
They remain visible for manual choices. Removing an ID restores following for future
changes. It does not replay previously skipped additions or removals.

This fork adds a **Modpack** card to the Downloads tab. It follows a modpack kept as Steam Workshop collections and proposes the changes your load order needs to match it. By default it follows The Progression Modpack's three collections, all by ferny:

| Collection | Workshop id |
| --- | --- |
| The Progression Modpack (1/3, called "Core" in #pack-updates) | `3521297585` |
| The Progression Content (2/3) | `3521319712` |
| The Progression Cosmetics (3/3) | `3637541646` |

If you don't use one of them, remove its id under **Set up**. Changing the collections starts over: the new set is a first look, not a change to the old one.

## What you see

The card sorts what it finds into four groups:

- **Left the pack:** mods that left the pack and are still in your list. Ticked.
- **New in the pack:** mods that came into the pack and are not in your list. Ticked. One that is not installed carries a **Not installed** chip.
- **In the pack, not in your list:** pack mods you left out before RimStack first looked, or declined since. Unticked; tick one to add it. A mod with a **Not on the Workshop** chip is one a collection still lists although Steam tells nothing of it (removed, hidden or private): it cannot be downloaded, so it is listed last here and never counts as a change.
- **In your list, not in the pack:** Workshop mods in your list that the pack does not hold, folded until you press Show. These are your own additions, or mods that left the pack before RimStack first looked. Unticked, and they stay unless you tick them.

Only the first two groups count as changes, and of those only the ones that wait for you: not a mod that is on its way from Steam, nor a ticked change while the pack is followed by itself. Their number is shown on the Downloads tab and in the Mods tab's review list, and a notice tells you once when it grows.

With Discord set up, each change also shows the pack author's note from #pack-updates, with a chip when the note says whether the change is safe mid-save. A change marked as not safe mid-save starts unticked.

## What Apply does

- **Ticked changes are made in the load order, in one step.** Mods that leave are deactivated. Mods that join are placed where their category and the load-order rules put them, the way a mod you activate by hand is placed. No other mod moves, and no Sort is needed.
- **Nothing reaches the game before Save.** Undo takes the whole step back, and the list as it was is kept in the history ("Before the modpack's changes").
- **A ticked mod that is not installed is subscribed to in Steam.** RimStack subscribes through Steam's own copy of the game, to all of them in one visit, and stays until Steam has brought them, for five minutes at most; Steam goes on by itself after, and keeps each mod up to date like any other subscription. The card shows "Waiting for its download" until the mod is there; it then joins the load order by itself, one after another as Steam brings them. These mods are not put on the Download list, which would only offer SteamCMD for them. There is no second Apply: the button is not shown when all that is left is a download. If Steam cannot be asked (it has no connection, say), the card says why, and RimStack asks again by itself.
- **Without Steam,** a ticked mod that is not installed goes on the Download list instead, and RimStack asks whether to download it with SteamCMD into the game's Mods folder (or to install SteamCMD first).
- **Unticked changes are declined.** They are not asked again and move to the two lower groups, where you can still tick them later.

## Following the pack by itself

Settings → **Follow the modpack by itself** is on at first. With it on, RimStack does what Apply and Save would, each time a look finds a change, as long as RimStack is open and the game is closed:

- **The ticked changes are made and saved.** Mods that left the pack are deactivated and new ones activated, placed as Apply places them, and the list is saved to the game at once. It is saved only if your list held no unsaved change of your own; otherwise the change is made and waits for your Save with the rest. The card says `Followed by itself and saved: … activated, … deactivated.`
- **A new mod that is not installed is subscribed to in Steam**, linked into the game's Mods folder once Steam has downloaded it, and activated and saved then. Unticked while it waits, it is not activated.
- **A mod that left the pack is unsubscribed in Steam** once the saved list no longer holds it, and its link in the game's Mods folder is taken away. Steam deletes its own folder; RimStack never deletes anything in Steam's folder. A mod you keep in your list stays subscribed.
- **What stays unticked waits on the card**, as a change the pack's author marked as not safe mid-save does. Tick it and press Apply when you are ready, or decline it. What you untick stays unticked when RimStack starts again.
- **While the game runs, nothing is changed.** The card says `The modpack's changes are made once the game is closed.`, looks at the disk every minute, and makes the changes once the game has closed.
- **A mod that has not come is asked for again**, with nothing to press: 3, 10 and 30 minutes after the last ask, then every hour, and each time RimStack starts. Steam is left to finish first what it is downloading. The card says how many mods are on their way and, where Steam's last download came to nothing, why, in Steam's own words (`File locked`, `No connection`). A mod that could not be unsubscribed from is asked about again ten minutes later.
- **Steam is opened when it is closed** (on Windows), with no window, as it opens with the system. RimStack does so by itself once while it runs: if you close Steam again, it stays closed until you press something that needs it.

### How Steam is asked

Steam takes each ask of RimStack's for the game starting and closing. What it does then was seen in its logs in December 2026:

- As the ask begins, Steam stops what it is downloading for the game, and goes on once the ask is over. Many short asks one after another kept a download from ever ending.
- In the first seconds it loads its list of subscriptions, and forgets the ones made before that is done.
- Asked to download several mods "at once" (its high priority), it brings only the last one named.

So RimStack asks for one thing at a time, at least 10 seconds after the last ask ended. An ask waits 3 seconds, subscribes to everything there is to subscribe to, and stays while Steam downloads it all in one go; a subscription Steam forgets is made again, and a mod is asked for by name only after 20 seconds in which nothing moved, never at high priority. Each ask, and what came of it, is a line in `diagnostics.log`: `Steam asked to subscribe …: done, 14 of 14 here, 95 s`.

Turn the setting off to make every change through Apply and Save yourself, as before.

## Play

One press of **Play** starts the game once everything is ready for it:

1. **It waits for what Steam is bringing:** new mods of the pack, and the updates RimStack or you asked Steam for. Steam is asked for them at once, and opened if it is closed. With nothing on its way, Play goes on at once.
2. **The mods that came are read,** and those of the pack join the list.
3. **The load order is sorted and saved.** One **Undo** takes the sort back. Of several orders as good as each other the sort picks one by the order it is given, so it is repeated until nothing moves any more. A line in `diagnostics.log` says how it went: `sorted before play: … moved, … rounds, … us`.
4. **The game starts.**

While it waits, the button says **Waiting**, and the box below it what for:

- **Play now** goes on without what has not come. The mods that are here are still read, sorted and saved, and Play still asks where something needs your word. Pressed once more, it starts the game at once with the list as it is saved.
- **Stop waiting** starts nothing.

An update or a mod that Play went on without is not waited for again until Steam has brought it, also after RimStack was closed. Where Steam brings nothing for three minutes, or refuses, the box says so. Without Steam, or with no connection, nothing is waited for. If the last check for updates got no answer, Play checks once more first.

Play asks first only where something needs your word:

- **Your own changes are not saved.** **Save and play** sorts and saves them with the rest; **Play with the saved list** starts the saved list as it is, with whatever is wrong in it. Both wait for Steam first.
- **Mods will cause errors that were not there at the last start.** What was wrong in the list the game was last started with is known, and does not stop Play again. The Mods tab still shows it.
- **The game emptied its list,** as it does on a new version, whether RimStack was open or not: **Restore last list** brings yours back.
- **The list was changed outside RimStack** while it was open, as on the game's own mods page. **Save and play** keeps the one RimStack shows, **Use file version** takes the other.
- **The mods or the list cannot be read,** also where the list was damaged while RimStack was open. The box says why. Each press of Play reads them again.

Whatever you answer, Play still waits for Steam as above, and asks again only about what is new since.

Settings → **Sort before playing** is on at first. With it off, Play sorts nothing: where sorting would move mods, its box says so and offers **Sort first**, which shows the new order for you to apply and save, as RimStack does without this fork.

The search for a broken mod starts the game with the list of each round as it is.

## What it will not do

- **It never removes a mod the pack did not hold** unless you tick it yourself in the last group. Your own patch mods that are not from the Workshop never appear at all.
- **It never loses a change.** A change waits until the *saved* list holds it or you decline it. If you apply and then close without saving, it is proposed again.
- **It never treats a Steam hiccup as a change.** If Steam does not return a collection, or returns one you follow without any mod, or the pack has shrunk to less than half its size, it proposes nothing and says why. What it found at the last good look stays on the card.
- **It never takes a list the game emptied for yours.** On a new version the game leaves only its own mods in its list. While the saved list holds less than half of the pack's installed mods, or a broken mod is being searched for, nothing is changed or unsubscribed by itself. The card says `The modpack's changes wait until your whole list of mods is back; Apply makes them now.`, and RimStack looks at the disk every minute until the list is back.
- **Not followed by itself, it never subscribes, downloads or unsubscribes on its own.** Only Apply, for the mods you ticked, or a button that says so does, and a mod that left the pack is deactivated and stays subscribed in Steam.
- **It never unsubscribes from a mod your saved list still holds**, and never from one that is not a pack mod that left the pack. The list is read from the disk again right before Steam is asked, so a mod you put back in the game's own menu stays. So does one RimStack cannot read, in the Mods folder or in Steam's own, until it can.

## How it keeps track

- **First look.** The pack as it is then is the starting point: nothing is ticked, because what your list already differs by may be your choice. From then on, whatever the pack adds or drops is a change.
- **Later looks.** At startup, every 30 minutes, and when you press **Check now**. Your ticks are kept from one look to the next. When mod folders change on disk, the card looks at them again without asking Steam.
- **Your own later edits are yours.** A pack mod you deactivate by hand after saving it is not proposed again; it shows under "In the pack, not in your list".
- **Every copy of a mod counts.** A Workshop folder, a link to one in the game's Mods folder (as in a copy of the game outside Steam), a SteamCMD download, and a local copy that notes its id in `About/PublishedFileId.txt` are all recognised.
- **One mod for each package ID.** RimWorld loads one mod of a package ID, and its list names mods by nothing else. Where the pack replaces a mod by another upload with the same package ID, your list keeps its place and means the new upload from then on; the old one is unsubscribed from. A new pack mod whose package ID your list has through a copy of your own is only shown, under "In the pack, not in your list".

Each look writes one line to `diagnostics.log` in RimStack's data folder, starting with `modpack look`, with the counts it found: the pack's mods, how many of them are installed and in your list, and how many rows each group holds.

## Discord setup (optional, about 5 minutes)

The collections alone drive everything above. Discord only adds the author's notes. The first time it is read, it also catches changes announced in the week before, where they came before RimStack's first look at the pack. A post read later never asks about its change again.

Discord only lets bots read channels in servers where the bot is a member. Using your own account login would break Discord's terms, so this needs a bot in a server you own:

1. **Make a server.** In Discord, create a private server for yourself.
2. **Follow the announcements.** In the Progression server, open #pack-updates and press **Follow**. Choose your server and a channel there, for example `#progression-updates`. From then on, every post is copied into that channel.
3. **Create a bot.** Go to https://discord.com/developers/applications and choose **New Application**. Open **Bot**, then **Reset Token**, and copy the token. On the same page, turn on **Message Content Intent**. Without it, Discord sends the bot empty messages.
4. **Invite the bot.** Open **OAuth2 → URL Generator**. Tick the scope `bot` and the permissions **View Channels** and **Read Message History**. Open the generated URL and add the bot to your server.
5. **Copy the channel id.** In Discord, go to Settings → Advanced and turn on **Developer Mode**. Then right-click your follow channel and choose **Copy Channel ID**.
6. **Enter the details in RimStack.** Go to Downloads → Modpack → **Set up**. Paste the channel id and the token, then press Save. The token is stored in Windows Credential Manager, not in a file.

Only posts copied after you follow the channel reach your server.

### Step 6 from a script

`rimstack --pack-discord=<channel id>` asks Discord for the channel with the token RimStack keeps, and exits 0 when the bot can read it. With `--token-stdin` it takes the token from the first line of its standard input, and keeps the channel id and the token once Discord has accepted them. A token Discord refuses, or a channel the bot cannot read, changes nothing.

On Windows, the fork's workflow builds an **update folder** (the `rimstack-update` artifact of a run). Its `Update RimStack.cmd` puts that build over a RimStack that is already installed, keeps the `rimstack.exe` it replaced beside itself, and opens RimStack when it is done. A file `settings.txt` in the folder, one `name=value` per line (for example `autoUpdates=on`), sets those settings once RimStack is closed, through `rimstack --keep-setting=name=value`; a setting RimStack refuses ends the run there with code 3, the new build already in place. Add a file `discord.txt` to the folder with two lines, `channel=<channel id>` and `application=<your bot's application id>`, and it does step 6 as well: it opens your bot's page, waits until you press **Reset Token** and then **Copy** there, and hands the copied token to RimStack. The token is never shown and never written to a file.

The parser reads lines such as `➖ "Work History" has been removed from Core`, `➕ Dubs Paint Shop added to Content`, and `"X" was re-added to Core`, each with its Workshop link on the line, below it, or in the post's embed. A server's own emoji, Markdown links and emphasis are ignored. A line without a link is treated as chat, not as a change. Where an announcement and the collections disagree, the collections win.

The parser was checked in December 2026 against a month of real #pack-updates posts, 126 changes in all; they are kept as a test in `crates/core/tests/data/pack_updates.tsv`. If a post's note does not show up on the card, the wording was not recognised; the change itself still arrives through the collections.

## Copy of the game outside Steam

To point RimStack at your copy outside Steam, open **Settings** and set the game folder (for example `C:\Users\<you>\Desktop\RimWorld.v1.7.5000\RimWorld`). RimStack then reads that copy's Mods folder, including the links into Steam's Workshop folder. Leave the Workshop folder unset: the game outside Steam only loads what is in its Mods folder.

Such a copy loads only its Mods folder, so a mod Steam downloads into its Workshop folder needs a link there. When Apply subscribes to a pack mod, RimStack watches Steam's Workshop folder (every few seconds for a quarter of an hour, then every minute) and, once Steam has finished the download, links the mod into the game's Mods folder the way the others are linked: a junction named by its Workshop id, leading to `steamapps\workshop\content\294100\<id>`. It then reads the mod folders again, and the mod joins the load order. Nothing is made where something of that name is already in the Mods folder, so a link your own tooling made first is left as it is. Steam updates the mod through the link.

A download counts as finished once Steam's record (`appworkshop_294100.acf`) lists it, or after its folder has been left alone for two minutes. Each link made is noted in `diagnostics.log` as `modpack linked …`.

A mod downloaded with SteamCMD instead (when Steam is not there) lands in that Mods folder as a real folder named by its Workshop id, next to your links. RimStack keeps such copies up to date itself; Steam does not.

### Every mod linked, when RimStack opens and before Play

When RimStack opens, before it reads the mods, and each time **Play** starts the copy directly (Settings → Play starts the game → directly), RimStack keeps the copy's Mods folder in step, as a launch script that links Workshop mods would. What Steam downloaded while RimStack was closed is so among the mods it reads first, and joins your list then where it waited for its download.

- Each folder that holds an `About/About.xml` in Steam's Workshop folder (`steamapps\workshop\content\294100`), then in RimSort's SteamCMD folder (`%LOCALAPPDATA%\RimSort\instances\Default\steam\steamapps\workshop\content\294100`), then in the game's `LocalMods` folder, gets a link in the Mods folder named as its folder. The first of those folders that holds a name wins.
- A link that leads nowhere, as one to a mod Steam has since deleted, is moved into `LinkBackup-RimStack` beside the Mods folder. A link that leads to another copy of a mod wanted from an earlier folder is moved there too, and made again to the one wanted.
- A link whose mod's `About.xml` cannot be read through it is taken away again, and the link it replaced is put back.
- A folder of the Mods folder's own, as your own patch mods, is never touched, and nothing is ever deleted.
- It does nothing while Steam's Workshop folder is not there, nor where the game reads Steam's folder itself, and it makes no change at all when more than 100 would be due at once (a game folder or a drive set wrongly). `diagnostics.log` notes what it did as `mod links kept in step …`.

A mod linked this way is in the Mods folder, not in your list: a pack mod joins the list through the pack, and any other you activate yourself.

### On the Workshop page and in the menus

The linked mods are your subscriptions there too: the Workshop page marks them as subscribed and offers to unsubscribe, a collection's mods are found to be activated, and **Unsubscribe…** works for one or several of them. A mod you unsubscribe from leaves with its link. One you subscribe to in RimStack is linked as soon as Steam has brought it, without waiting for the next start.

### Updates through the links

A link into Steam's Workshop folder counts as Steam's mod, whatever the link is named. Steam updates these mods by itself, also while the game is not played through Steam, but it stops after an update that failed, and a file some program holds open is enough for that: `File locked` in `Steam\logs\content_log.txt` names the file. Until that is over Steam leaves RimWorld and its mods alone; **Verify integrity of game files** wakes it. An ask of RimStack's brings the mods even so: while it stays, Steam takes the game for running, and downloads the mods without the game's own update. RimStack looks after each mod on its own: the Downloads tab compares Steam's record of the mod (`appworkshop_294100.acf`) with the Workshop and lists the ones behind, and with **Automatic updates** on (Settings) it asks Steam for them, every half hour at most while some are behind. A Steam that is at its own updates, or was closed and is opened for them, is left to bring them by itself. Nothing is fetched while the game runs; the next check after it closes asks again.

RimStack never runs `git pull` inside Steam's Workshop folder, even for a mod whose author shipped its `.git` folder: Steam owns that folder, and a pull there would be undone, or would break, at Steam's next update.

## How 1,600 mods are read

RimStack reads each mod's code, sounds and textures once and keeps what it found in `mod-code.json`. A mod Steam installed is read again when Steam's record gives it another version, when its folder is made anew, or when a DLL is added to it or taken away. The original looks at every file of every mod at each start to see whether one changed, which with 1,600 mods takes a quarter of a minute on Windows. So a change you make by hand inside a mod Steam keeps is noticed at that mod's next update; it concerns only the mod's category and what RimStack says about its code. Every other mod, as your own in `LocalMods`, is looked through at each start, and read again once one of its files changed.

The first start of another build of RimStack reads every mod again, as does the first one after an update of the game: a minute or so with 1,600 mods.

## Files

All of these are kept in RimStack's data folder:

- `mod-code.json`: what was read of each mod's files, by mod folder
- `pack-setup.json`: the collections and the channel id
- `pack.json`: the pack as last read, the changes that still wait on you, the mods awaited, and the announcements already read
- `snapshots/`: the load order as it was before each applied change

`pack.json` also holds the mods that left the pack and wait to be unsubscribed in Steam. `diagnostics.log` notes each step that follows the pack: `modpack applied …`, `modpack subscribed in Steam to …`, `modpack linked …` and `modpack unsubscribed in Steam from …`.

A `pack.json` written by the first version of this fork is read as it is. `pack-pending.json` from that version is no longer used.

## Windows build

`.github/workflows/fork-windows.yml` builds the installer and zip on every push to `progression-pack-sync`, and the run's **Artifacts** section holds them (`rimstack-windows`). The build publishes nothing. GitHub keeps Actions switched off on a new fork until you enable them in the fork's **Actions** tab.

`.github/workflows/fork-tests.yml` runs the tests on Linux, and those of the core on Windows as well, with the lint and the formatting, for that branch and for any branch under `try/`: a change can be tried there before it goes into the branch the builds are made from. It also keeps what `cargo fmt` would change as the run's `format` artifact.

### A build left for RimStack to put in place

On Windows, RimStack puts a new build in place by itself when it starts. Leave two files in the `update` folder inside RimStack's data folder (`%LOCALAPPDATA%\RimStack\update`), `rimstack.zip` first and `build.txt` last, as the update folder holds them:

- `rimstack.zip` holds `rimstack.exe` alone;
- `build.txt` gives its `commit=`, its `sha256=` and its `size=` in bytes.

At the next start, before it shows anything, RimStack checks the size and the SHA-256, puts the new `rimstack.exe` in the place of the one running, keeps the one it replaced as `rimstack-previous.exe`, starts the new build with the same arguments and ends. It then takes the two files away. A build whose size or SHA-256 differs from `build.txt` is never put in place, and is taken away; one that could not be put in place for a file reason stays for the next start. A build left that is the one running is taken away. A started build never takes another one, so a build can never start itself in a loop. A `settings.txt` left in the same folder (`name=value` lines) is kept once, at the same start, and taken away. Each step is a line in `diagnostics.log` (`build … put in place of build …`).

RimStack's update notice still watches upstream's releases. Installing an upstream release replaces this fork's build and removes the Modpack card.
