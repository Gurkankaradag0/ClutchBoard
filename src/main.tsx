import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { invoke } from '@tauri-apps/api/core'
import '@/lib/migrate'
import '@/lib/context-menu'
import '@/i18n'
import '@/styles/globals.css'
import App from '@/App'

// Keep a versioned copy of non-secret browser preferences available to the native importer.
const exportNativeState = async () => {
    const values: Record<string, string> = {}
    for (const key of ['clutchboard:lang', 'clutchboard:recent', 'clutchboard:seen', 'clutchboard:chat-seen']) {
        const value = window.localStorage.getItem(key)
        if (value !== null) values[key] = value
    }
    await invoke('export_webview_state', { values })
}

void (async () => {
    const exporter = await invoke<boolean>('is_legacy_export_mode').catch(() => false)
    if (exporter) {
        try {
            await exportNativeState()
        } catch {
            await invoke('legacy_export_failed').catch(() => undefined)
        }
        return
    }

    // A failed background snapshot must not prevent the existing React app from opening.
    void exportNativeState().catch(() => undefined)
    createRoot(document.getElementById('root')!).render(
        <StrictMode>
            <App />
        </StrictMode>
    )
})()
