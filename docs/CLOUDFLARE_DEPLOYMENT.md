# Deploy Sandeep Database to Cloudflare

Sandeep Database can run as a Cloudflare Worker API backed by a SQLite-backed Durable Object. The API is hosted by Workers; persistent database records live in the Durable Object's attached SQLite storage. This setup does not use D1, Turso, or a separately hosted database.

## 1. Create a Cloudflare API token

In the Cloudflare dashboard, create an API token with the permissions needed to deploy Workers and manage Durable Objects for the target account. Keep the token private.

## 2. Add GitHub repository secrets

Open the repository:

https://github.com/chsandeep829-bot/Sandeep-Database/settings/secrets/actions

Add:
- `CLOUDFLARE_API_TOKEN`
- `CLOUDFLARE_ACCOUNT_ID`

Do not put either value in source files, commits, or chat messages.

## 3. Add the database API token as a Worker secret

Generate a random secret of at least 32 characters. For example, on a trusted local terminal:

```bash
openssl rand -hex 32
```

After the first deployment, set the Worker secret from the repository root:

```bash
npx wrangler secret put SDB_API_TOKEN
```

Paste the generated value into the hidden prompt. Do not commit it. The health endpoint is public; all database endpoints require `Authorization: Bearer <SDB_API_TOKEN>`.

## 4. Deploy

Push a commit to `main`, or run the workflow manually from GitHub Actions. The workflow:
1. Runs the Rust unit tests and release build.
2. Checks the Worker JavaScript and Wrangler configuration.
3. Deploys the Worker when both Cloudflare repository secrets are configured.

The first deployment creates the SQLite-backed Durable Object namespace through the migration in `wrangler.jsonc`.

## 5. Test the API

After deployment, open the Worker URL and check:

```bash
curl https://sandeep-database-api.<your-subdomain>.workers.dev/health
```

Then test an authenticated write:

```bash
curl -X PUT "https://sandeep-database-api.<your-subdomain>.workers.dev/v1/kv/hello" \
  -H "Authorization: Bearer $SDB_API_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"value":"Hello from Sandeep Database"}'
```

Use the deployed Worker URL as `SDB_API_URL` in applications that connect to this API.

## Important notes

- Cloudflare's SQLite-backed Durable Object storage is the actual hosted database engine for this deployment. It is not the Rust append-only `.sdb` file engine.
- The Rust engine remains in the repository for local development and Termux. Its local database file is not automatically imported into Cloudflare. A separate, authenticated import/export migration is needed if existing local records must be transferred.
- This initial Cloudflare version uses one Durable Object named `sandeep-primary`. It is a single-database prototype, not a multi-tenant hosted database platform.
- Cloudflare free-plan quotas and current Durable Object storage pricing apply. Check your Cloudflare dashboard for account-specific limits and charges before production use.
- Keep backups and test recovery before storing important data. Do not assume a Worker deployment itself backs up or restores database contents.
