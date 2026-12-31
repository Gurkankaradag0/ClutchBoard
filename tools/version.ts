// The app version lives in native-app/Cargo.toml; package.json mirrors it.
//
//   bun run set-version                   list and check the current versions
//   bun run set-version 0.7.1             set both
//   bun run set-version patch|minor|major bump from the highest current version
//
// Only the version line is replaced, so formatting and line endings stay intact.

import { readFileSync, writeFileSync } from 'fs'
import { dirname, join } from 'path'
import { fileURLToPath } from 'url'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..')

// First match is the package version in each file.
const TARGETS = [
    { label: 'native-app/Cargo.toml', file: join(ROOT, 'native-app', 'Cargo.toml'), line: /^(version\s*=\s*")([^"]+)(")/m },
    { label: 'package.json', file: join(ROOT, 'package.json'), line: /^(\s*"version"\s*:\s*")([^"]+)(")/m }
]

const SEMVER = /^(\d+)\.(\d+)\.(\d+)$/

const read = (t: (typeof TARGETS)[number]) => {
    const raw = readFileSync(t.file, 'utf8')
    const current = raw.match(t.line)?.[2]
    if (!current) throw new Error(`version field not found: ${t.file}`)
    return { ...t, raw, current }
}

/** The version both files agree on, or an error naming them. */
export const appVersion = () => {
    const states = TARGETS.map(read)
    const [first] = states
    if (!first || !SEMVER.test(first.current) || states.some((s) => s.current !== first.current)) throw new Error(`Versions must match (x.y.z): ${states.map((s) => `${s.label} ${s.current}`).join(', ')}. Run: bun run set-version <version>`)
    return first.current
}

const rank = (version: string) => {
    const m = version.match(SEMVER)
    return m ? Number(m[1]) * 1_000_000 + Number(m[2]) * 1_000 + Number(m[3]) : -1
}

const bump = (version: string, kind: string) => {
    const [major = 0, minor = 0, patch = 0] = version.split('.').map(Number)
    if (kind === 'major') return `${major + 1}.0.0`
    if (kind === 'minor') return `${major}.${minor + 1}.0`
    return `${major}.${minor}.${patch + 1}`
}

const main = () => {
    const arg = process.argv[2]
    if (!arg) {
        console.log(`Version ${appVersion()}\nUsage: bun run set-version <version | patch | minor | major>`)
        return
    }
    const states = TARGETS.map(read)
    const highest = states.map((s) => s.current).sort((a, b) => rank(b) - rank(a))[0]!
    const next = ['major', 'minor', 'patch'].includes(arg) ? bump(highest, arg) : arg
    if (!SEMVER.test(next)) throw new Error(`Invalid version "${next}", expected 1.2.3`)
    // The updater only installs higher versions.
    if (rank(next) < rank(highest)) console.warn(`${next} is lower than ${highest}; installed apps won't update to it.`)
    for (const s of states) {
        writeFileSync(s.file, s.raw.replace(s.line, `$1${next}$3`))
        console.log(`  ${s.label.padEnd(22)} ${s.current} -> ${next}`)
    }
    console.log(`\nVersion ${next}. To publish: bun run release -- "notes"`)
}

if (import.meta.main) main()
