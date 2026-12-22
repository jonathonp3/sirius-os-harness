# Session sync and sharing

Vega and Lyra can synchronize chats through a folder that you already sync to
a cloud drive or network share, such as Nextcloud, Syncthing, Dropbox, or a
mounted NAS directory. The harness does not run a hosted account service.

## Setup

1. Choose a folder already synchronized by your cloud client. Do not point
   sync at the app's data directory.
2. Open **Sync** in Vega's header or Lyra's top bar.
3. Enter a **Your name** value. This is your owner namespace in the shared
   folder.
4. Enter the **Sync folder** path, or use **Browse…** in Vega.
5. Save, then click **Sync now**.

Both apps use the same `sync.json` under the shared Sirius Harness config
directory.

## What sync does

- Each owner writes session logs and metadata under
  `users/<owner-id>/sessions/` in the sync folder.
- Sessions are compared by their log modification time. The newer log wins:
  a local session is pushed when it is newer, and a newer remote session is
  pulled into the local chat list.
- Sessions that exist only in your own remote namespace are pulled in, so
  another device signed in with the same owner name sees them.
- Sessions from other owners are listed under **Shared sessions**.
- **Import copy** copies a shared session into your local chat list with a
  title that names the original owner. The copy is then an ordinary local
  session and will be pushed under your own namespace on later syncs.

## Multi-user model

The owner name is the identity. Two devices using the same owner name share
one namespace; two different owner names share sessions through the read-only
**Shared sessions** list and explicit import copies. Access control is the
shared folder's access control: anyone who can read the folder can read the
sessions in it.

Changing your owner name starts a new namespace. The old namespace remains in
the folder and is treated as another owner's shared sessions.

## Current limitations

- Last-write-wins per session log; there is no merge or conflict UI.
- Deleting a local session does not delete the remote copy.
- Shared sessions are not encrypted by the harness and there is no hosted
  login or per-user password. Use the cloud provider's sharing and access
  controls.
- Shared-session import discards no messages, but membership in the local
  chat list is resolved at import time. Re-run sync to pull later updates to
  your own namespaces.
