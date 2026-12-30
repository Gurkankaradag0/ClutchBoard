// Builds the Tauri localStorage exporter plus a native Windows installer served to both updater platforms.
// Signing key: ~/.tauri/clutchboard.key or TAURI_SIGNING_PRIVATE_KEY.

import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'fs'
import { homedir } from 'os'
import { join, resolve } from 'path'

const KEY_PATH = join(homedir(), '.tauri', 'clutchboard.key')
const pkg = JSON.parse(readFileSync('package.json', 'utf8')) as { version: string; repository?: string | { url?: string } }
const version = pkg.version
const notes = process.argv[2] ?? `v${version}`
const repoUrl = typeof pkg.repository === 'string' ? pkg.repository : (pkg.repository?.url ?? '')
const repo = repoUrl.match(/github\.com[/:]([^/]+\/[^/.]+)/)?.[1]
if (!repo || repo.startsWith('OWNER/')) {
    console.error('package.json "repository" must be a GitHub URL, e.g. "https://github.com/user/repo"')
    process.exit(1)
}

const endpoint = `https://github.com/${repo}/releases/latest/download/latest.json`
const conf = JSON.parse(readFileSync(join('src-tauri', 'tauri.conf.json'), 'utf8')) as { plugins?: { updater?: { endpoints?: string[] } } }
if (!conf.plugins?.updater?.endpoints?.includes(endpoint)) {
    console.error(`tauri.conf.json plugins.updater.endpoints must include:\n  ${endpoint}`)
    process.exit(1)
}

const key = process.env.TAURI_SIGNING_PRIVATE_KEY ?? (existsSync(KEY_PATH) ? readFileSync(KEY_PATH, 'utf8') : '')
if (!key) {
    console.error(`No signing key: ${KEY_PATH} missing and TAURI_SIGNING_PRIVATE_KEY is empty.`)
    process.exit(1)
}
const signingEnv = {
    ...process.env,
    TAURI_SIGNING_PRIVATE_KEY: key,
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? ''
}

console.log(`Building v${version} Tauri compatibility exporter...`)
const build = Bun.spawnSync(['bun', 'tauri', 'build'], { stdio: ['inherit', 'inherit', 'inherit'], env: signingEnv })
if (build.exitCode !== 0) process.exit(build.exitCode ?? 1)

console.log('Building native ClutchBoard...')
const nativeBuild = Bun.spawnSync(['cargo', 'build', '--release', '--manifest-path', join('native-app', 'Cargo.toml')], {
    stdio: ['inherit', 'inherit', 'inherit']
})
if (nativeBuild.exitCode !== 0) process.exit(nativeBuild.exitCode ?? 1)

const nativeExe = resolve('native-app', 'target', 'release', 'clutchboard.exe')
const nativeSetup = resolve('native-app', 'target', 'release', 'ClutchBoard-Setup.exe')
const nativeIcon = resolve('native-app', 'assets', 'icons', 'icon.ico')
const nativeHeaderImage = resolve('native-app', 'assets', 'windows', 'nsis-header.bmp')
const nativeSidebarImage = resolve('native-app', 'assets', 'windows', 'nsis-sidebar.bmp')
const legacyExporterExe = resolve('src-tauri', 'target', 'release', 'clutchboard.exe')
const cargoHome = process.env.CARGO_HOME ?? join(homedir(), '.cargo')
const cargoRegistry = join(cargoHome, 'registry', 'src')
const webviewVersion = readFileSync(join('src-tauri', 'Cargo.lock'), 'utf8').match(/name = "webview2-com-sys"\r?\nversion = "([^"]+)"/)?.[1]
const registryRoots = existsSync(cargoRegistry)
    ? readdirSync(cargoRegistry).filter((directory) => directory.startsWith('index.crates.io-'))
    : []
const webview2Loader = webviewVersion
    ? registryRoots
        .map((registryRoot) => join(cargoRegistry, registryRoot, `webview2-com-sys-${webviewVersion}`, 'x64', 'WebView2Loader.dll'))
        .find((path) => existsSync(path)) ?? ''
    : ''
const localNsis = join(process.env.LOCALAPPDATA ?? '', 'tauri', 'NSIS', 'makensis.exe')
const configuredNsis = process.env.MAKENSIS_PATH
const pathResult = Bun.spawnSync(['where.exe', 'makensis.exe'], { stdout: 'pipe', stderr: 'ignore' })
const nsisOnPath = pathResult.exitCode === 0
    ? pathResult.stdout.toString().split(/\r?\n/).find((path) => path.trim())?.trim()
    : undefined
const makensis = configuredNsis && existsSync(configuredNsis)
    ? configuredNsis
    : nsisOnPath && existsSync(nsisOnPath)
      ? nsisOnPath
      : localNsis
if (!existsSync(makensis)) {
    console.error('Native installer requires makensis.exe. Set MAKENSIS_PATH or install NSIS.')
    process.exit(1)
}
if (!existsSync(legacyExporterExe) || !webview2Loader || !existsSync(webview2Loader)) {
    console.error('Tauri compatibility exporter executable or the x64 WebView2Loader.dll from webview2-com-sys is missing.')
    process.exit(1)
}

console.log('Building native Windows installer...')
const nativeInstallerBuild = Bun.spawnSync([
    makensis,
    `/DVERSION=${version}`,
    `/DAPP_EXE=${nativeExe}`,
    `/DLEGACY_EXPORTER_EXE=${legacyExporterExe}`,
    `/DWEBVIEW2_LOADER=${webview2Loader}`,
    `/DICON_FILE=${nativeIcon}`,
    `/DHEADER_IMAGE=${nativeHeaderImage}`,
    `/DSIDEBAR_IMAGE=${nativeSidebarImage}`,
    `/DOUT_FILE=${nativeSetup}`,
    join('native-app', 'installer', 'ClutchBoard.nsi')
], { stdio: ['inherit', 'inherit', 'inherit'] })
if (nativeInstallerBuild.exitCode !== 0) process.exit(nativeInstallerBuild.exitCode ?? 1)

console.log('Signing native Windows installer...')
const nativeSign = Bun.spawnSync(['bun', 'tauri', 'signer', 'sign', nativeSetup, '--app-version', version], {
    stdio: ['inherit', 'inherit', 'inherit'],
    env: signingEnv
})
if (nativeSign.exitCode !== 0) process.exit(nativeSign.exitCode ?? 1)
if (!existsSync(`${nativeSetup}.sig`)) {
    console.error('Native installer signature was not produced.')
    process.exit(1)
}

mkdirSync('release', { recursive: true })
const legacyFileName = `ClutchBoard_${version}_x64-setup.exe`
const nativeFileName = 'ClutchBoard-Setup.exe'
const legacyUpdatePackage = join('release', legacyFileName)
copyFileSync(nativeSetup, legacyUpdatePackage)
copyFileSync(nativeSetup, join('release', nativeFileName))

console.log('Signing native installer for the legacy Tauri updater platform...')
const legacyUpdateSign = Bun.spawnSync([
    'bun', 'tauri', 'signer', 'sign', legacyUpdatePackage, '--app-version', version
], { stdio: ['inherit', 'inherit', 'inherit'], env: signingEnv })
if (legacyUpdateSign.exitCode !== 0) process.exit(legacyUpdateSign.exitCode ?? 1)
if (!existsSync(`${legacyUpdatePackage}.sig`)) {
    console.error('Native installer signature for the legacy updater platform was not produced.')
    process.exit(1)
}

const tag = `v${version}`
const base = `https://github.com/${repo}/releases/download/${tag}`
const latest = {
    version,
    notes,
    pub_date: new Date().toISOString(),
    platforms: {
        'windows-x86_64': {
            signature: readFileSync(`${legacyUpdatePackage}.sig`, 'utf8').trim(),
            url: `${base}/${legacyFileName}`
        },
        'windows-x86_64-native': {
            signature: readFileSync(`${nativeSetup}.sig`, 'utf8').trim(),
            url: `${base}/${nativeFileName}`
        }
    }
}
writeFileSync(join('release', 'latest.json'), JSON.stringify(latest, null, 4) + '\n')

console.log('Verifying both signed packages against release/latest.json...')
const verify = Bun.spawnSync([
    'cargo',
    'run',
    '--manifest-path',
    join('native-app', 'Cargo.toml'),
    '--bin',
    'verify-updater-signatures',
    '--',
    'release'
], { stdio: ['inherit', 'inherit', 'inherit'] })
if (verify.exitCode !== 0) process.exit(verify.exitCode ?? 1)

console.log(`release/${nativeFileName} (native updater package)\nrelease/${legacyFileName} (legacy updater route to native setup)\nrelease/latest.json\nRelease tag: v${version}`)
