// Release build of the app (and of the release tool with `--tool`), without the builder's paths
// in the binaries.
//
//   bun run build

import { homedir } from 'os'
import { join, resolve } from 'path'

export const ROOT = resolve(import.meta.dirname, '..')
export const MANIFEST = join(ROOT, 'native-app', 'Cargo.toml')
export const TARGET_DIR = resolve(ROOT, process.env.CARGO_TARGET_DIR ?? join('native-app', 'target'))

const fail = (message: string): never => {
    console.error(message)
    process.exit(1)
}

const sysroot = () => {
    const result = Bun.spawnSync(['rustc', '--print', 'sysroot'], { cwd: ROOT })
    return result.exitCode === 0 ? result.stdout.toString().trim() : fail('rustc --print sysroot failed')
}

// rustc applies the last matching prefix, so the home folder comes first.
const prefixes = (): [string, string][] => [
    [homedir(), '/home'],
    [process.env.RUSTUP_HOME ?? join(homedir(), '.rustup'), '/rustup'],
    [sysroot(), '/sysroot'],
    [process.env.CARGO_HOME ?? join(homedir(), '.cargo'), '/cargo'],
    [ROOT, '/src']
]

export const cargoBuild = (args: string[]) => {
    const env = { ...process.env }
    // Either would replace the flags of .cargo/config.toml (crt-static) and the ones below.
    delete env.RUSTFLAGS
    delete env.CARGO_ENCODED_RUSTFLAGS
    const remap = prefixes()
    // C sources (aws-lc) carry `__FILE__`; MSVC trims these prefixes from it.
    const trim = remap.map(([from]) => `/d1trimfile:${from}\\`).join(' ')
    env.CFLAGS_x86_64_pc_windows_msvc = [env.CFLAGS_x86_64_pc_windows_msvc, trim].filter(Boolean).join(' ')
    // Merged with (not replacing) the list in .cargo/config.toml. PDBALTPATH keeps only the file name.
    const flags = [...remap.map(([from, to]) => `--remap-path-prefix=${from}=${to}`), '-Clink-arg=/PDBALTPATH:%_PDB%']
    const result = Bun.spawnSync(['cargo', 'build', '--release', '--manifest-path', MANIFEST, '--config', `target.x86_64-pc-windows-msvc.rustflags=${JSON.stringify(flags)}`, ...args], {
        cwd: ROOT,
        env,
        stdio: ['inherit', 'inherit', 'inherit']
    })
    if (result.exitCode !== 0) fail('cargo build failed')
}

export const buildApp = (extra: string[] = []) => cargoBuild(['-p', 'clutchboard', ...extra])
export const buildTool = (extra: string[] = []) => cargoBuild(['-p', 'clutchboard-platform', '--features', 'release-tools', '--bin', 'release-tool', ...extra])

// Extra arguments go to cargo (`-j 6`, `-v`).
if (import.meta.main) {
    const args = process.argv.slice(2)
    const extra = args.filter((a) => a !== '--tool')
    buildApp(extra)
    if (args.includes('--tool')) buildTool(extra)
}
