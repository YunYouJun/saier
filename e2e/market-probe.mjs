// Sent on stdin to the deployed storage container. Read-only, with no credential output.
import { readFileSync } from 'node:fs'
import process from 'node:process'
import pg from 'pg'
import { createProviders } from './providers.mjs'

const env = process.env
const [runId, slug, ...keys] = process.argv.slice(2)
const db = new pg.Client({
  ssl: { ca: readFileSync(env.PGSSLROOTCERT, 'utf8'), rejectUnauthorized: true },
  statement_timeout: 5000,
})
async function probe() {
  try {
    await db.connect()
    await db.query('BEGIN READ ONLY')
    const { rows: [catalog] } = await db.query('SELECT count(*)::int AS count, coalesce(sum(size_bytes),0)::int AS bytes FROM file_service.brush_listings WHERE NOT hidden')
    const { rows } = await db.query(`
    SELECT slug, revision, size_bytes AS size, object_key AS key,
      (SELECT count(DISTINCT owner_uid)::int FROM file_service.brush_reactions r
       WHERE r.slug=l.slug AND r.owner_uid<>l.owner_uid) AS readers
    FROM file_service.brush_listings l WHERE metadata->>'name'=$1 OR slug=$2
  `, [`Saier QA ${runId}`, slug])
    const { rows: reactions } = await db.query('SELECT kind FROM file_service.brush_reactions WHERE slug=$1 ORDER BY kind', [slug])
    await db.query('COMMIT')
    const remaining = []
    if (keys.length) {
      const { stores } = createProviders({ privateBucket: env.PRIVATE_COS_BUCKET, region: env.PRIVATE_COS_REGION, sessionFile: env.COS_SESSION_FILE })
      for (const key of keys) {
        try {
          await stores.private.headObject(key)
          remaining.push(key)
        }
        catch (e) {
          if (e.statusCode !== 404)
            throw e
        }
      }
    }
    process.stdout.write(JSON.stringify({ catalog, rows, reactions: reactions.map(r => r.kind), remaining }))
  }
  catch {
    console.error('Storage verification failed')
    process.exitCode = 1
  }
  finally {
    await db.end()
  }
}

void probe()
