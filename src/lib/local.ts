import { invoke } from '@tauri-apps/api/core'
import { useQueries, useQuery } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { fetchMatches, type Match } from '@/lib/api'
import type { Party } from '@/lib/stats'

// Local Riot Client bridge (riot_local.rs, read-only). null when closed, error string on failure.
// Riot payloads are PascalCase and change between patches, so these types are loose.

export type LocalStatus = { puuid: string; region: string; shard: string }

export type Identity = { Subject?: string; PlayerCardID?: string; PlayerTitleID?: string; AccountLevel?: number; Incognito?: boolean; HideAccountLevel?: boolean; PreferredLevelBorderID?: string }

type Expression = { AssetID?: string; TypeID?: string }
type SpraySel = { SprayID?: string }

export type PersonalGun = { ID: string; SkinID?: string; SkinLevelID?: string; ChromaID?: string; CharmLevelID?: string }
export type MyLoadout = {
    puuid: string
    region: string
    /** From the local chat session; null if chat wasn't ready. */
    name: { gameName: string; tagLine: string } | null
    loadout: { Subject: string; Guns?: PersonalGun[]; Sprays?: SpraySel[]; ActiveExpressions?: Expression[]; Identity?: Identity; Incognito?: boolean }
}

type SocketItem = { ID: string; Item: { ID: string; TypeID: string } }
type MatchLoadout = { Subject: string; Items?: Record<string, { ID: string; TypeID: string; Sockets?: Record<string, SocketItem> }>; Sprays?: { SpraySelections?: SpraySel[] }; Expressions?: { AESSelections?: Expression[] } }

export type LivePlayer = { Subject: string; TeamID?: string; CharacterID?: string; CharacterSelectionState?: string; PlayerIdentity?: Identity; CompetitiveTier?: number }

export type LiveMatch = {
    phase: 'core-game' | 'pregame'
    puuid: string
    /** Player whose match this is (you or a searched profile). */
    target: string
    region: string
    match: { MapID?: string; ModeID?: string; QueueID?: string; Players?: LivePlayer[]; AllyTeam?: { TeamID: string; Players: LivePlayer[] } }
    // core-game: { Loadouts: [{ CharacterID, Loadout }] }, pregame: { Loadouts: [Loadout] }
    loadouts: { Loadouts?: (MatchLoadout | { CharacterID: string; Loadout: MatchLoadout })[] } | null
    names: { Subject: string; GameName: string; TagLine: string }[] | null
    /** puuid -> partyId (your party + friends' presences). */
    parties: Record<string, string>
}

// Polling only while My Account / Live Match is open: local status every 5s while closed,
// live match every 10s to catch agent select -> in game.
const STATUS_POLL = 5_000
const LIVE_POLL = 10_000

export const useLocalStatus = (poll = false) =>
    useQuery({ queryKey: ['local', 'status'], queryFn: () => invoke<LocalStatus | null>('local_status'), staleTime: STATUS_POLL, refetchOnWindowFocus: true, refetchInterval: (q) => (poll && !q.state.data ? STATUS_POLL : false), retry: false })

export const useMyLoadout = (enabled: boolean) => useQuery({ queryKey: ['local', 'loadout'], queryFn: () => invoke<MyLoadout | null>('local_my_loadout'), enabled, staleTime: 60_000, refetchOnWindowFocus: true, retry: false })

export const useLiveMatch = (enabled: boolean, target?: string) =>
    useQuery({ queryKey: ['local', 'live', target ?? 'me'], queryFn: () => invoke<LiveMatch | null>('local_live_match', { puuid: target ?? null }), enabled, staleTime: LIVE_POLL, refetchInterval: enabled ? LIVE_POLL : false, refetchOnWindowFocus: true, retry: false })

/**
 * Is a searched player in a match right now? Riot may refuse this for other players; the button just
 * stays hidden then. No polling.
 */
export const useLiveOf = (puuid: string | undefined, enabled: boolean) =>
    useQuery({ queryKey: ['local', 'live', puuid], queryFn: () => invoke<LiveMatch | null>('local_live_match', { puuid }), enabled: enabled && !!puuid, staleTime: 30_000, refetchOnWindowFocus: true, retry: false, throwOnError: false })

// Chat (Riot Client chat, works without Valorant). Polled only while a friends/chat panel is shown.

/** `state` null = offline. `product` 'mobile' = Riot Mobile (away once the app is closed). `party`: [size, max]. */
export type Friend = { puuid: string; pid: string; gameName: string; gameTag: string; note: string; state: 'chat' | 'away' | 'dnd' | null; product: string | null; activity: 'lobby' | 'queue' | 'select' | 'game' | null; party: [number, number] | null; queue: string | null }
/** `time` is epoch ms as a string; `cid` of a direct message is the friend's pid. */
export type ChatMessage = { id: string; cid: string; puuid: string; body: string; time: string; type: string }

export const useFriends = (poll: boolean) => useQuery({ queryKey: ['local', 'friends'], queryFn: () => invoke<{ me: string; friends: Friend[] } | null>('local_friends'), staleTime: 10_000, refetchInterval: poll ? 10_000 : false, retry: false })

/** `cid` null = every conversation (for unread counts). */
export const useMessages = (cid: string | null, enabled: boolean) => useQuery({ queryKey: ['local', 'messages', cid ?? 'all'], queryFn: () => invoke<ChatMessage[] | null>('local_messages', { cid }), enabled, refetchInterval: enabled ? 3_000 : false, retry: false })

// Last read message time per conversation. Shared by every window (same origin).
const SEEN_KEY = 'clutchboard:chat-seen'

const readSeen = (): Record<string, number> => {
    try {
        const saved = localStorage.getItem(SEEN_KEY)
        if (saved) return JSON.parse(saved) as Record<string, number>
        // First run: older messages count as read.
        const fresh = { '*': Date.now() }
        localStorage.setItem(SEEN_KEY, JSON.stringify(fresh))
        return fresh
    } catch {
        return {}
    }
}

export const markSeen = (cid: string, time: number) => {
    const seen = readSeen()
    if ((seen[cid] ?? 0) >= time) return
    try {
        localStorage.setItem(SEEN_KEY, JSON.stringify({ ...seen, [cid]: time }))
    } catch {
        // storage unavailable
    }
}

/** cid -> messages from the friend newer than the last one read. */
export const unreadCounts = (messages: ChatMessage[], me: string) => {
    const seen = readSeen()
    const out = new Map<string, number>()
    for (const m of messages) {
        if (m.puuid === me || Number(m.time) <= (seen[m.cid] ?? seen['*'] ?? 0)) continue
        out.set(m.cid, (out.get(m.cid) ?? 0) + 1)
    }
    return out
}

// Loadouts

const CHROMA_TYPE = '3ad1b2b2-acdb-4524-852f-954a76ddae0a'
const BUDDY_TYPE = 'dd3bf334-87f3-40bd-b043-682a57a8dc3a'
const SPRAY_TYPE = 'd5f120f8-ff8c-4aac-92ea-f2b5acbe9475'
const EMPTY = new Set(['', '00000000-0000-0000-0000-000000000000', '90f0a554-41b3-355b-6846-74a27aa3f7b9'])

export type Equipped = { weaponId: string; chromaId?: string; skinId?: string; buddyLevelId?: string }
export type ExpressionItem = { id: string; kind: 'spray' | 'flex' }
export type PlayerLoadout = { guns: Equipped[]; expressions: ExpressionItem[] }

const toExpressions = (sprays: SpraySel[] = [], aes: Expression[] = []): ExpressionItem[] => {
    // Newer payloads use AESSelections (sprays + flex), older ones SpraySelections.
    const items = aes.length ? aes.map((e) => ({ id: e.AssetID ?? '', kind: (e.TypeID?.toLowerCase() === SPRAY_TYPE ? 'spray' : 'flex') as ExpressionItem['kind'] })) : sprays.map((s) => ({ id: s.SprayID ?? '', kind: 'spray' as const }))
    return items.filter((i) => !EMPTY.has(i.id.toLowerCase()))
}

export const fromPersonal = (l: MyLoadout['loadout']): PlayerLoadout => ({
    guns: (l.Guns ?? []).map((g) => ({ weaponId: g.ID.toLowerCase(), chromaId: g.ChromaID, skinId: g.SkinID, buddyLevelId: g.CharmLevelID })),
    expressions: toExpressions(l.Sprays, l.ActiveExpressions)
})

const fromMatch = (l: MatchLoadout): PlayerLoadout => ({
    guns: Object.entries(l.Items ?? {}).map(([weaponId, item]) => {
        const sockets = Object.values(item.Sockets ?? {})
        const of = (type: string) => sockets.find((s) => s.Item.TypeID === type)?.Item.ID
        return { weaponId: weaponId.toLowerCase(), chromaId: of(CHROMA_TYPE), buddyLevelId: of(BUDDY_TYPE) }
    }),
    expressions: toExpressions(l.Sprays?.SpraySelections, l.Expressions?.AESSelections)
})

/** puuid -> loadout, for both pregame and core-game shapes. */
export const matchLoadouts = (live: LiveMatch) => {
    const out = new Map<string, PlayerLoadout>()
    for (const entry of live.loadouts?.Loadouts ?? []) {
        const l = 'Loadout' in entry ? entry.Loadout : entry
        out.set(l.Subject, fromMatch(l))
    }
    return out
}

/** Vandal, Phantom, Operator, Sheriff: shown first per player; the rest on demand. */
export const FEATURED_WEAPONS = ['9c82e19d-4575-0200-1a81-3eacf00cf872', 'ee8e8d15-496b-07ac-e5f6-8fae5d4c7b1a', 'a03b24d3-4319-996d-0f8c-94bbfba1dfc7', 'e336c6b8-418d-9340-d77f-7a9e4cfe0702']

export const livePlayers = (live: LiveMatch) => live.match.Players ?? live.match.AllyTeam?.Players ?? []

// Hidden names (on request, one player at a time)

export type RevealedName = { name: string; tag: string }
/** Why each step failed, shown in the tooltip. */
export type RevealResult = RevealedName | { failed: string[] }

const why = (e: unknown) => (typeof e === 'object' && e && 'kind' in e ? String((e as { kind: string }).kind) : String(e))

/**
 * Tries Henrik by puuid (cached, forced, v1), then the duo's Henrik match history,
 * then Riot's name-service as a last resort.
 */
export const revealName = async (puuid: string, region: string, duos: string[]): Promise<RevealResult> => {
    const failed: string[] = []
    const henrikTries: { label: string; path: string[]; query: [string, string][]; fresh: boolean }[] = [
        { label: 'Henrik v2', path: ['v2', 'by-puuid', 'account', puuid], query: [], fresh: false },
        { label: 'Henrik v2 force', path: ['v2', 'by-puuid', 'account', puuid], query: [['force', 'true']], fresh: true },
        { label: 'Henrik v1', path: ['v1', 'by-puuid', 'account', puuid], query: [], fresh: false }
    ]
    for (const tr of henrikTries) {
        try {
            const r = await invoke<{ data?: { name?: string; tag?: string } }>('henrik', { path: tr.path, query: tr.query, ttl: 3600, fresh: tr.fresh })
            if (r.data?.name) return { name: r.data.name, tag: r.data.tag ?? '' }
            failed.push(`${tr.label}: empty`)
        } catch (e) {
            failed.push(`${tr.label}: ${why(e)}`)
        }
    }
    for (const duo of duos) {
        try {
            const hit = (await fetchMatches(region, duo, '', 0)).flatMap((m) => m.players).find((p) => p.puuid === puuid)
            if (hit?.name) return { name: hit.name, tag: hit.tag }
            failed.push('duo history: not found')
        } catch (e) {
            failed.push(`duo history: ${why(e)}`)
        }
    }
    try {
        const n = await invoke<{ GameName: string; TagLine: string } | null>('local_name', { puuid })
        if (n?.GameName) return { name: n.GameName, tag: n.TagLine }
        failed.push('name-service: empty')
    } catch (e) {
        failed.push(`name-service: ${why(e)}`)
    }
    return { failed }
}

// Skin index (valorant-api.com)

type VaWeapon = {
    uuid: string
    displayName: string
    category: string
    displayIcon: string
    shopData: { cost: number } | null
    skins: { uuid: string; displayName: string; displayIcon: string | null; contentTierUuid: string | null; chromas: { uuid: string; displayName: string; displayIcon: string | null; fullRender: string | null }[]; levels: { uuid: string; displayIcon: string | null }[] }[]
}

export type SkinInfo = { weaponId: string; weaponName: string; category: string; cost: number; skinName: string; image: string; tierColor?: string }

const CATEGORY_ORDER = ['Sidearm', 'SMG', 'Shotgun', 'Rifle', 'Sniper', 'Heavy', 'Melee']
export const categoryRank = (c: string) => CATEGORY_ORDER.indexOf(c.replace('EEquippableCategory::', ''))

/** chroma/skin/level uuid -> image + name; `order` is the buy menu order (category, price). */
export const useSkinIndex = (enabled: boolean) => {
    const { i18n } = useTranslation()
    return useQuery({
        queryKey: ['va', 'skins', i18n.language],
        enabled,
        staleTime: Infinity,
        gcTime: Infinity,
        queryFn: async () => {
            const lang = i18n.language === 'tr' ? 'tr-TR' : 'en-US'
            const [weapons, tiers] = await Promise.all([
                fetch(`https://valorant-api.com/v1/weapons?language=${lang}`).then((r) => r.json() as Promise<{ data: VaWeapon[] }>),
                fetch('https://valorant-api.com/v1/contenttiers').then((r) => r.json() as Promise<{ data: { uuid: string; highlightColor: string }[] }>)
            ])
            const tierColor = new Map(tiers.data.map((t) => [t.uuid, `#${t.highlightColor.slice(0, 6)}`]))
            const byId = new Map<string, SkinInfo>()
            const weaponsById = new Map<string, SkinInfo>()
            for (const w of weapons.data) {
                const base = { weaponId: w.uuid, weaponName: w.displayName, category: w.category.replace('EEquippableCategory::', ''), cost: w.shopData?.cost ?? 0 }
                weaponsById.set(w.uuid, { ...base, skinName: w.displayName, image: w.displayIcon })
                for (const s of w.skins) {
                    const info = (image: string | null | undefined): SkinInfo => ({ ...base, skinName: s.displayName, image: image ?? s.displayIcon ?? w.displayIcon, tierColor: s.contentTierUuid ? tierColor.get(s.contentTierUuid) : undefined })
                    byId.set(s.uuid, info(s.chromas[0]?.fullRender ?? s.displayIcon))
                    for (const c of s.chromas) byId.set(c.uuid, { ...info(c.fullRender ?? c.displayIcon), skinName: c.displayName || s.displayName })
                    for (const l of s.levels) byId.set(l.uuid, info(s.chromas[0]?.fullRender ?? l.displayIcon))
                }
            }
            const order = [...weaponsById.values()].sort((a, b) => categoryRank(a.category) - categoryRank(b.category) || a.cost - b.cost).map((w) => w.weaponId)
            return { byId, weaponsById, order }
        }
    })
}

export type SkinIndex = NonNullable<ReturnType<typeof useSkinIndex>['data']>

export const resolveSkin = (index: SkinIndex, e: Equipped) => (e.chromaId && index.byId.get(e.chromaId.toLowerCase())) || (e.skinId && index.byId.get(e.skinId.toLowerCase())) || index.weaponsById.get(e.weaponId)

export const buddyImg = (levelId: string) => `https://media.valorant-api.com/buddylevels/${levelId}/displayicon.png`
export const expressionImg = (e: ExpressionItem) => `https://media.valorant-api.com/${e.kind === 'spray' ? 'sprays' : 'flex'}/${e.id}/displayicon.png`
export const levelBorderImg = (id: string) => `https://media.valorant-api.com/levelborders/${id}/levelnumberappearance.png`

/** The local "tr" deployment is "eu" on Henrik. */
export const henrikRegion = (region: string) => (['eu', 'na', 'latam', 'br', 'ap', 'kr'].includes(region) ? region : 'eu')

// Lobby intel: hidden names and premades, filled in automatically while the Live Match page or
// panel is open (user decision 2026-10-30). Each lobby player's last 10 matches are read once.

/** undefined: not asked, 'pending': looking up, { failed }: not found */
export type Reveal = RevealedName | { failed: string[] } | 'pending' | undefined
export const isName = (r: Reveal): r is RevealedName => typeof r === 'object' && 'name' in r

/** `inferred`: seen queuing together in recent matches, not confirmed by your party or a friend's presence. */
export type LobbyParty = Party & { inferred: boolean }

const HISTORY_STALE = 10 * 60_000

/**
 * Parties of 2+ in the lobby -> color per puuid (same --party-N palette as the scoreboard). Known
 * parties (yours, friends' presence) are joined with players who shared a party_id in one of the
 * `histories` (each player's recent matches, same order as `puuids`).
 */
export const lobbyParties = (puuids: string[], known: Record<string, string>, histories: (Match[] | undefined)[]) => {
    const lobby = new Set(puuids)
    const parent = new Map(puuids.map((p) => [p, p]))
    const find = (x: string): string => {
        const up = parent.get(x) ?? x
        return up === x ? x : find(up)
    }
    const union = (a: string, b: string) => parent.set(find(a), find(b))
    for (const [a, pid] of Object.entries(known)) for (const [b, other] of Object.entries(known)) if (a < b && pid === other && lobby.has(a) && lobby.has(b)) union(a, b)
    puuids.forEach((puuid, i) => {
        for (const m of histories[i] ?? []) {
            const me = m.players.find((x) => x.puuid === puuid)
            if (!me?.party_id) continue
            for (const x of m.players) if (x.puuid !== puuid && x.party_id === me.party_id && lobby.has(x.puuid)) union(puuid, x.puuid)
        }
    })
    const parties = new Map<string, LobbyParty>()
    let next = 0
    for (const members of Map.groupBy(puuids, find).values()) {
        if (members.length < 2) continue
        const pids = new Set(members.map((p) => known[p]))
        const party = { color: next++ % 5, size: members.length, inferred: pids.size > 1 || pids.has(undefined) }
        for (const p of members) parties.set(p, party)
    }
    return parties
}

export const useLobbyIntel = (live: LiveMatch | null | undefined, enabled: boolean, isHidden: (p: LivePlayer) => boolean) => {
    const players = live ? livePlayers(live) : []
    const region = henrikRegion(live?.region ?? 'eu')
    const known = live?.parties ?? {}
    const histories = useQueries({
        queries: players.map((p) => ({ queryKey: ['lobby', 'matches', p.Subject], queryFn: () => fetchMatches(region, p.Subject, '', 0), enabled, staleTime: HISTORY_STALE, retry: false }))
    })

    // A hidden player's own entry in their matches carries the Riot ID.
    const fromHistory = players.map((p, i) => {
        if (!isHidden(p)) return undefined
        for (const m of histories[i]?.data ?? []) {
            const me = m.players.find((x) => x.puuid === p.Subject)
            if (me?.name) return { name: me.name, tag: me.tag }
        }
        return undefined
    })
    const reveals = useQueries({
        queries: players.map((p, i) => {
            const duos = known[p.Subject] ? Object.entries(known).flatMap(([puuid, pid]) => (pid === known[p.Subject] && puuid !== p.Subject ? [puuid] : [])) : []
            const settled = histories[i]?.isSuccess || histories[i]?.isError
            return { queryKey: ['lobby', 'reveal', p.Subject], queryFn: () => revealName(p.Subject, region, duos), enabled: enabled && isHidden(p) && !!settled && !fromHistory[i], staleTime: HISTORY_STALE, retry: false }
        })
    })
    const names = new Map<string, Reveal>()
    players.forEach((p, i) => {
        if (!isHidden(p)) return
        const found = fromHistory[i] ?? reveals[i]?.data
        names.set(p.Subject, found ?? (histories[i]?.isPending || reveals[i]?.isFetching ? 'pending' : undefined))
    })

    const parties = lobbyParties(
        players.map((p) => p.Subject),
        known,
        histories.map((h) => h.data)
    )
    return { names, parties, loading: histories.some((h) => h.isFetching) }
}
