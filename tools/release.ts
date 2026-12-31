// Builds the native app and its NSIS installer, signs it and writes release/latest.json.
//
//   bun run release -- "notes"
//
// Signing key (read by the release tool only): TAURI_SIGNING_PRIVATE_KEY, or
// CLUTCHBOARD_SIGNING_KEY, or ~/.tauri/clutchboard.key.

import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'fs'
import { join, resolve } from 'path'
import { buildApp, buildTool, TARGET_DIR } from './build'
import { appVersion } from './version'

const fail = (message: string): never => {
    console.error(message)
    process.exit(1)
}

const run = (cmd: string[]) => {
    const result = Bun.spawnSync(cmd, { stdio: ['inherit', 'inherit', 'inherit'] })
    if (result.exitCode !== 0) fail(`failed: ${cmd[0]} ${cmd[1] ?? ''}`)
}

const version = appVersion()
const notes = process.argv[2] ?? `v${version}`

const pkg = JSON.parse(readFileSync('package.json', 'utf8')) as { repository?: string }
const repo = pkg.repository?.match(/github\.com[/:]([^/]+\/[^/.]+)/)?.[1] ?? fail('package.json "repository" must be a GitHub URL')
// Installed apps only look here.
if (!readFileSync(join('native-app', 'platform', 'src', 'updater.rs'), 'utf8').includes(`https://github.com/${repo}/releases/latest/download/latest.json`)) fail(`the updater endpoint in updater.rs does not match ${repo}`)

const makensis = [process.env.MAKENSIS_PATH, Bun.which('makensis'), join(process.env.LOCALAPPDATA ?? '', 'tauri', 'NSIS', 'makensis.exe')].find((p) => p && existsSync(p)) ?? fail('makensis.exe not found: set MAKENSIS_PATH or install NSIS')

const releaseDir = resolve('release')

console.log(`Building v${version}...`)
buildApp()
buildTool()
const exe = join(TARGET_DIR, 'release', 'clutchboard.exe')
const tool = join(TARGET_DIR, 'release', 'release-tool.exe')
run([tool, 'check-exe', exe])

mkdirSync(releaseDir, { recursive: true })
const setupName = 'ClutchBoard-Setup.exe'
// Same installer under the name the Tauri releases used.
const legacyName = `ClutchBoard_${version}_x64-setup.exe`
const setup = join(releaseDir, setupName)
run([makensis, '/V2', `/DVERSION=${version}`, `/DAPP_EXE=${exe}`, `/DASSETS=${resolve('native-app', 'assets')}`, `/DOUT_FILE=${setup}`, resolve('native-app', 'installer', 'ClutchBoard.nsi')])
copyFileSync(setup, join(releaseDir, legacyName))

const asset = (name: string) => {
    run([tool, 'sign', join(releaseDir, name), version])
    return { signature: readFileSync(join(releaseDir, `${name}.sig`), 'utf8').trim(), url: `https://github.com/${repo}/releases/download/v${version}/${name}` }
}
const latest = {
    version,
    notes,
    pub_date: new Date().toISOString(),
    platforms: { 'windows-x86_64': asset(legacyName), 'windows-x86_64-native': asset(setupName) }
}
writeFileSync(join(releaseDir, 'latest.json'), JSON.stringify(latest, null, 4) + '\n')
run([tool, 'verify', releaseDir])

console.log(`\nrelease/${setupName}\nrelease/${legacyName}\nrelease/latest.json\nRelease tag: v${version}`)
