# Session sync and sharing

Vega and Lyra can synchronize chats in two modes:

1. **Shared folder** — a folder already synchronized by a cloud client such as
   Nextcloud, Syncthing, Dropbox, or a mounted NAS.
2. **Hosted server** — an authenticated dashboard backend run with accounts and
   per-account bearer tokens.

Both apps use the same `sync.json` under the shared Sirius Harness config
directory and the same **Sync** panel.

## Shared-folder setup

1. Choose a folder already synchronized by your cloud client. Do not point
   sync at the app's data directory.
2. Open **Sync** in Vega's header or Lyra's top bar.
3. Select **Shared folder**.
4. Enter a **Your name** value and the **Sync folder** path.
5. Save, then click **Sync now**.

Each owner writes session logs and metadata under
`users/<owner-id>/sessions/` in the sync folder. Sessions are compared by
their log modification time; the newer log wins.

## Hosted-server setup

The hosted server is a harness backend started with an admin token, for
example:

```bash
harness-desktop serve --port 8798 --token "$ADMIN_TOKEN"
```

Create an account with the admin token:

```bash
curl -sS -X POST http://HOST:8798/api/sync/accounts \
  -H "Authorization: Bearer $ADMIN_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"name":"Alice"}'
```

The response contains the account and its one-time account token. Give that
token to the user, not the admin token. Account administration is available
through:

```text
GET    /api/sync/accounts
POST   /api/sync/accounts          {"name":"Alice"}
DELETE /api/sync/accounts/{id}
```

These endpoints require the server admin token. The account token is used by
the hosted sync endpoints:

```text
GET  /api/sync/hosted/list
PUT  /api/sync/hosted/session
GET  /api/sync/hosted/session/{owner_id}/{session_id}
```

In the app:

1. Open **Sync** and select **Hosted server**.
2. Enter the sync server URL and the account token.
3. Save, then click **Sync now**.

Hosted sync stores sessions on the server under the account namespace. The
account token is hashed on the server; the local copy lives in `sync.json`
with mode `0600`.

## What sync does

- Each owner/account writes session logs and metadata under
  `users/<owner-id>/sessions/`.
- Sessions are compared by their log modification time. The newer log wins:
  a local session is pushed when it is newer, and a newer remote session is
  pulled into the local chat list.
- Sessions that exist only in your own remote namespace are pulled in.
- Sessions from other owners/accounts are listed under **Shared sessions**.
- **Import copy** copies a shared session into your local chat list with a
  title that names the original owner. The copy is then an ordinary local
  session and will be pushed under your own namespace on later syncs.

## Multi-user model

**Shared folder:** the owner name is the identity, and access control is the
shared folder's access control.

**Hosted server:** each account has an ID, display name, and bearer token. A
token authenticates only for that account's namespace. All authenticated
accounts can see the other accounts' sessions in the shared-session list and
can import a copy. The admin token is separate and is used only for account
administration.

## Current limitations

- Last-write-wins per session log; there is no merge or conflict UI.
- Deleting a local session does not delete the remote copy.
- Shared sessions are not encrypted by the harness. Hosted-account tokens are
  hashed at rest, but use HTTPS (for example through a reverse proxy) when the
  server is reachable outside a trusted network.
- Hosted accounts have no registration UI, roles, or admin UI; use the
  documented admin endpoints. There is no per-account encryption.
- Shared-session import discards no messages, but membership in the local
  chat list is resolved at import time. Re-run sync to pull later updates to
  your own namespaces.
