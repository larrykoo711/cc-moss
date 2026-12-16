// @larry-ui-source: components/ai/media-lightbox-and-versions.tsx
import {
  RiAddLine,
  RiArrowLeftSLine,
  RiArrowRightSLine,
  RiCheckLine,
  RiCheckboxCircleLine,
  RiCloseLine,
  RiCodeSSlashLine,
  RiDeleteBinLine,
  RiDownload2Line,
  RiEyeLine,
  RiEyeOffLine,
  RiFileCopyLine,
  RiFileTextLine,
  RiFocus3Line,
  RiFullscreenExitLine,
  RiFullscreenLine,
  RiGridLine,
  RiHistoryLine,
  RiInformationLine,
  RiLayoutMasonryLine,
  RiMapPin2Line,
  RiPlayCircleLine,
  RiPushpin2Line,
  RiRefreshLine,
  RiSubtractLine,
} from '@remixicon/react'
import { Dialog, Popover } from 'radix-ui'
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
} from 'react'
import { isComposingKey } from '../hooks/use-composed-input'
import { NON_INPUT_POPOVER_FOCUS_PROPS } from '../hooks/use-focus-recovery'
import { useScrollFade } from '../hooks/use-scroll-fade'

/* -------------------------------------------------------------------------- */
/* 1. MediaLightbox — Zero-Dep Multi-Format Media Lightbox (P8)               */
/* -------------------------------------------------------------------------- */

export interface MediaLightboxMetaItem {
  label: string
  value: string
  mono?: boolean
  /** Layout role inside the info popover: `'path'` renders in a dedicated muted bottom path block. */
  kind?: 'default' | 'path'
}

export interface MediaLightboxItem {
  id: string
  kind: 'image' | 'video' | 'html' | 'document' | 'custom'
  src?: string
  /** Sandboxed HTML markup rendered inside `<iframe sandbox="" srcDoc={...} />` when `kind === 'html'`. */
  html?: string
  /** Optional custom React artwork/renderer when demonstrating or rendering SVG scenes / custom slides. */
  renderVisual?: (mode: 'stage' | 'thumb') => ReactNode
  alt: string
  caption?: string
  dimensions?: string
  downloadUrl?: string
  /** Optional structured key/value metadata chips displayed in the bottom info bar. */
  meta?: readonly MediaLightboxMetaItem[]
}

export interface MediaLightboxInfoLabels {
  infoTrigger?: string
  copyAll?: string
  copied?: string
  copyValue?: string
  dimensions?: string
}

export interface MediaLightboxProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  items: readonly MediaLightboxItem[]
  activeIndex: number
  onIndexChange: (nextIndex: number) => void
  onDownload?: (item: MediaLightboxItem) => void
  /** Enable Fullscreen API toggle button & `F` keyboard shortcut. Defaults to `true`. */
  enableFullscreen?: boolean
  /** Enable horizontal pointer/touch swipe navigation when `zoom <= 1`. Defaults to `true`. */
  enableSwipe?: boolean
  /** Render the legacy bottom metadata pill bar below the stage. Defaults to `false` (metadata lives in the top-right info popover). */
  showBottomMeta?: boolean
  /** Optional localized strings for the top-right info popover and copy controls. */
  infoLabels?: MediaLightboxInfoLabels
}

const ZOOM_STEPS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 3, 4] as const
const MIN_ZOOM = ZOOM_STEPS[0]
const MAX_ZOOM = ZOOM_STEPS[ZOOM_STEPS.length - 1]
const SWIPE_DISTANCE_THRESHOLD = 56
const SWIPE_VELOCITY_THRESHOLD = 0.35
const SWIPE_MIN_FLICK_DISTANCE = 16
const INTERACTIVE_TARGET_SELECTOR =
  'button, a, input, textarea, select, iframe, video, [contenteditable="true"], [data-lightbox-interactive="true"]'

interface ZoomViewState {
  zoom: number
  offset: { x: number; y: number }
}

interface PanSession {
  pointerId: number
  x: number
  y: number
  ox: number
  oy: number
  moved: boolean
}

interface PinchSession {
  startDistance: number
  startZoom: number
  startOffset: { x: number; y: number }
  startMid: { x: number; y: number }
}

interface SwipeSession {
  pointerId: number
  startX: number
  startY: number
  startTime: number
  lastX: number
  lastTime: number
  vx: number
  dx: number
  locked: 'pending' | 'horizontal' | 'vertical'
}

function clampZoom(v: number): number {
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, Math.round(v * 100) / 100))
}

function clampValue(v: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, v))
}

function isInteractiveTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false
  return Boolean(target.closest(INTERACTIVE_TARGET_SELECTOR))
}

/**
 * Zero-dependency React frosted lightbox replacing PhotoSwipe (P8).
 * Built on Radix Dialog for focus trapping, scroll lock, Escape handling,
 * focal-point wheel/double-click/pinch zoom (25%-400%), inertial horizontal swipe,
 * Fullscreen API (`F`), multi-format slides (image/video/html/document/custom),
 * structured bottom metadata chips, and thumbnail rail scrubbing.
 */
export function MediaLightbox({
  open,
  onOpenChange,
  items,
  activeIndex,
  onIndexChange,
  onDownload,
  enableFullscreen = true,
  enableSwipe = true,
  showBottomMeta = false,
  infoLabels,
}: Readonly<MediaLightboxProps>) {
  const safeIndex = items.length > 0 ? Math.min(Math.max(activeIndex, 0), items.length - 1) : 0
  const current = items[safeIndex]
  const isZoomable = current?.kind === 'image'
  const isSwipeableKind =
    current?.kind === 'image' || current?.kind === 'custom' || current?.kind === 'document'
  const canSwipe = enableSwipe && isSwipeableKind && items.length > 1
  const fullscreenSupported =
    enableFullscreen && typeof document !== 'undefined' && document.fullscreenEnabled !== false

  const [view, setView] = useState<ZoomViewState>({ zoom: 1, offset: { x: 0, y: 0 } })
  const [swipeX, setSwipeX] = useState(0)
  const [isPanning, setIsPanning] = useState(false)
  const [isPinching, setIsPinching] = useState(false)
  const [isSwiping, setIsSwiping] = useState(false)
  const [isFullscreen, setIsFullscreen] = useState(false)
  const [infoOpen, setInfoOpen] = useState(false)
  const [infoPinned, setInfoPinned] = useState(false)
  const [copiedKey, setCopiedKey] = useState<string | null>(null)

  const containerRef = useRef<HTMLDivElement | null>(null)
  const infoTriggerRef = useRef<HTMLButtonElement | null>(null)
  const infoListScrollRef = useScrollFade<HTMLDListElement>(undefined, {
    axis: 'y',
    fadePx: 18,
  })
  const stageRef = useRef<HTMLDivElement | null>(null)
  const transformRef = useRef<HTMLDivElement | null>(null)
  const infoOpenTimerRef = useRef<number | null>(null)
  const infoCloseTimerRef = useRef<number | null>(null)
  const copyResetTimerRef = useRef<number | null>(null)
  const viewRef = useRef<ZoomViewState>(view)
  viewRef.current = view

  const stageRectRef = useRef<{ left: number; top: number; width: number; height: number } | null>(
    null,
  )
  const mediaSizeRef = useRef<{ width: number; height: number } | null>(null)
  const rafIdRef = useRef<number | null>(null)
  const pendingFrameRef = useRef<{ view?: ZoomViewState; swipeX?: number } | null>(null)
  const enteredFullscreenRef = useRef(false)

  const activePointersRef = useRef<Map<number, { x: number; y: number }>>(new Map())
  const panRef = useRef<PanSession | null>(null)
  const pinchRef = useRef<PinchSession | null>(null)
  const swipeRef = useRef<SwipeSession | null>(null)
  const suppressClickRef = useRef(false)

  const zoom = view.zoom
  const offset = view.offset
  const isInteracting = isPanning || isPinching || isSwiping

  const measureStageGeometry = useCallback(() => {
    const rect = stageRef.current?.getBoundingClientRect()
    if (rect && (rect.width > 0 || rect.height > 0)) {
      stageRectRef.current = {
        left: rect.left,
        top: rect.top,
        width: rect.width,
        height: rect.height,
      }
    } else {
      stageRectRef.current = null
    }
    const transformEl = transformRef.current
    if (transformEl) {
      mediaSizeRef.current = {
        width: transformEl.offsetWidth,
        height: transformEl.offsetHeight,
      }
    } else {
      mediaSizeRef.current = null
    }
  }, [])

  const cancelPendingFrame = useCallback(() => {
    if (rafIdRef.current !== null && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(rafIdRef.current)
    }
    rafIdRef.current = null
    pendingFrameRef.current = null
  }, [])

  const scheduleFrameUpdate = useCallback((update: { view?: ZoomViewState; swipeX?: number }) => {
    pendingFrameRef.current = {
      ...pendingFrameRef.current,
      ...update,
    }
    if (rafIdRef.current !== null) return
    if (typeof requestAnimationFrame !== 'function') {
      const next = pendingFrameRef.current
      pendingFrameRef.current = null
      if (next?.view) setView(next.view)
      if (next?.swipeX !== undefined) setSwipeX(next.swipeX)
      return
    }
    rafIdRef.current = requestAnimationFrame(() => {
      rafIdRef.current = null
      const next = pendingFrameRef.current
      pendingFrameRef.current = null
      if (!next) return
      if (next.view) setView(next.view)
      if (next.swipeX !== undefined) setSwipeX(next.swipeX)
    })
  }, [])

  const getStageFocalPoint = useCallback(
    (clientX: number, clientY: number, useCached = false) => {
      let rect = useCached ? stageRectRef.current : null
      if (!rect) {
        const live = stageRef.current?.getBoundingClientRect()
        if (live && (live.width > 0 || live.height > 0)) {
          rect = {
            left: live.left,
            top: live.top,
            width: live.width,
            height: live.height,
          }
          stageRectRef.current = rect
        }
      }
      if (!rect || (rect.width === 0 && rect.height === 0)) {
        return { x: 0, y: 0 }
      }
      return {
        x: clientX - (rect.left + rect.width / 2),
        y: clientY - (rect.top + rect.height / 2),
      }
    },
    [],
  )

  const clampOffset = useCallback((x: number, y: number, targetZoom: number, useCached = false) => {
    if (targetZoom <= 1) return { x: 0, y: 0 }
    let stageRect = useCached ? stageRectRef.current : null
    if (!stageRect) {
      const live = stageRef.current?.getBoundingClientRect()
      if (live && (live.width > 0 || live.height > 0)) {
        stageRect = {
          left: live.left,
          top: live.top,
          width: live.width,
          height: live.height,
        }
        stageRectRef.current = stageRect
      }
    }
    let mediaSize = useCached ? mediaSizeRef.current : null
    if (!mediaSize) {
      const transformEl = transformRef.current
      if (transformEl) {
        mediaSize = {
          width: transformEl.offsetWidth,
          height: transformEl.offsetHeight,
        }
        mediaSizeRef.current = mediaSize
      }
    }

    const stageW = stageRect?.width ?? 0
    const stageH = stageRect?.height ?? 0
    const mediaW = mediaSize?.width ?? 0
    const mediaH = mediaSize?.height ?? 0

    const baseW =
      mediaW > 0 ? Math.max(mediaW, stageW * 0.75) : stageW > 0 ? stageW : 960
    const baseH =
      mediaH > 0 ? Math.max(mediaH, stageH * 0.75) : stageH > 0 ? stageH : 640

    const maxX = Math.max(0, ((targetZoom - 1) * baseW) / 2)
    const maxY = Math.max(0, ((targetZoom - 1) * baseH) / 2)

    return {
      x: clampValue(x, -maxX, maxX),
      y: clampValue(y, -maxY, maxY),
    }
  }, [])

  const applyZoom = useCallback(
    (
      nextOrUpdater: number | ((prev: number) => number),
      focal?: { x: number; y: number },
    ) => {
      setView((prev) => {
        const nextZoom = clampZoom(
          typeof nextOrUpdater === 'function' ? nextOrUpdater(prev.zoom) : nextOrUpdater,
        )
        if (nextZoom <= 1) {
          return { zoom: nextZoom, offset: { x: 0, y: 0 } }
        }
        const ratio = nextZoom / prev.zoom
        const fx = focal?.x ?? 0
        const fy = focal?.y ?? 0
        const rawX = fx - (fx - prev.offset.x) * ratio
        const rawY = fy - (fy - prev.offset.y) * ratio
        return {
          zoom: nextZoom,
          offset: clampOffset(rawX, rawY, nextZoom),
        }
      })
    },
    [clampOffset],
  )

  const clearInfoTimers = useCallback(() => {
    if (infoOpenTimerRef.current !== null && typeof window !== 'undefined') {
      window.clearTimeout(infoOpenTimerRef.current)
    }
    if (infoCloseTimerRef.current !== null && typeof window !== 'undefined') {
      window.clearTimeout(infoCloseTimerRef.current)
    }
    infoOpenTimerRef.current = null
    infoCloseTimerRef.current = null
  }, [])

  const handleInfoPointerEnter = useCallback(
    (event: PointerEvent<HTMLElement>) => {
      if (event.pointerType !== 'mouse' || typeof window === 'undefined') return
      if (infoCloseTimerRef.current !== null) {
        window.clearTimeout(infoCloseTimerRef.current)
        infoCloseTimerRef.current = null
      }
      if (infoOpen) return
      if (infoOpenTimerRef.current !== null) {
        window.clearTimeout(infoOpenTimerRef.current)
      }
      infoOpenTimerRef.current = window.setTimeout(() => {
        infoOpenTimerRef.current = null
        setInfoOpen(true)
      }, 120)
    },
    [infoOpen],
  )

  const handleInfoPointerLeave = useCallback(
    (event: PointerEvent<HTMLElement>) => {
      if (event.pointerType !== 'mouse' || typeof window === 'undefined') return
      if (infoOpenTimerRef.current !== null) {
        window.clearTimeout(infoOpenTimerRef.current)
        infoOpenTimerRef.current = null
      }
      if (infoPinned) return
      if (infoCloseTimerRef.current !== null) {
        window.clearTimeout(infoCloseTimerRef.current)
      }
      infoCloseTimerRef.current = window.setTimeout(() => {
        infoCloseTimerRef.current = null
        setInfoOpen(false)
      }, 180)
    },
    [infoPinned],
  )

  const handleInfoOpenChange = useCallback(
    (nextOpen: boolean) => {
      clearInfoTimers()
      setInfoOpen(nextOpen)
      if (!nextOpen) {
        setInfoPinned(false)
      }
    },
    [clearInfoTimers],
  )

  const handleInfoTriggerClick = useCallback(() => {
    clearInfoTimers()
    if (infoOpen && infoPinned) {
      setInfoPinned(false)
      setInfoOpen(false)
    } else {
      setInfoPinned(true)
      setInfoOpen(true)
    }
  }, [clearInfoTimers, infoOpen, infoPinned])

  const copyInfoText = useCallback((text: string, key: string) => {
    if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
      void navigator.clipboard.writeText(text).catch(() => {})
    } else if (typeof document !== 'undefined') {
      const ta = document.createElement('textarea')
      ta.value = text
      ta.setAttribute('readonly', '')
      ta.style.position = 'fixed'
      ta.style.opacity = '0'
      document.body.appendChild(ta)
      ta.select()
      try {
        document.execCommand('copy')
      } catch {
        // Ignore clipboard fallback errors in restricted contexts.
      }
      document.body.removeChild(ta)
    }
    setCopiedKey(key)
    if (typeof window !== 'undefined') {
      if (copyResetTimerRef.current !== null) {
        window.clearTimeout(copyResetTimerRef.current)
      }
      copyResetTimerRef.current = window.setTimeout(() => {
        copyResetTimerRef.current = null
        setCopiedKey((prev) => (prev === key ? null : prev))
      }, 1600)
    }
  }, [])

  const resolvedInfoLabels = useMemo(
    () => ({
      infoTrigger: infoLabels?.infoTrigger ?? 'Media details',
      copyAll: infoLabels?.copyAll ?? 'Copy all',
      copied: infoLabels?.copied ?? 'Copied',
      copyValue: infoLabels?.copyValue ?? 'Copy',
      dimensions: infoLabels?.dimensions ?? 'Dimensions',
    }),
    [infoLabels],
  )

  const infoRows = useMemo<MediaLightboxMetaItem[]>(() => {
    if (!current) return []
    const rows: MediaLightboxMetaItem[] = current.meta ? [...current.meta] : []
    if (
      current.dimensions &&
      !rows.some((entry) => entry.value === current.dimensions)
    ) {
      rows.push({
        label: resolvedInfoLabels.dimensions,
        value: current.dimensions,
        mono: true,
      })
    }
    return rows
  }, [current, resolvedInfoLabels.dimensions])

  const standardInfoRows = useMemo(
    () => infoRows.filter((entry) => entry.kind !== 'path'),
    [infoRows],
  )
  const pathInfoRows = useMemo(
    () => infoRows.filter((entry) => entry.kind === 'path'),
    [infoRows],
  )

  useEffect(() => {
    cancelPendingFrame()
    clearInfoTimers()
    stageRectRef.current = null
    mediaSizeRef.current = null
    setView({ zoom: 1, offset: { x: 0, y: 0 } })
    setSwipeX(0)
    setIsPanning(false)
    setIsPinching(false)
    setIsSwiping(false)
    setInfoOpen(false)
    setInfoPinned(false)
    setCopiedKey(null)
    activePointersRef.current.clear()
    panRef.current = null
    pinchRef.current = null
    swipeRef.current = null
    suppressClickRef.current = false
  }, [safeIndex, open, cancelPendingFrame, clearInfoTimers])

  useEffect(() => {
    if (!open || typeof window === 'undefined') return
    const onResize = () => measureStageGeometry()
    window.addEventListener('resize', onResize, { passive: true })
    return () => window.removeEventListener('resize', onResize)
  }, [open, measureStageGeometry])

  useEffect(() => {
    if (typeof document === 'undefined') return
    const syncFullscreen = () => {
      const fsEl = document.fullscreenElement
      const container = containerRef.current
      if (!fsEl) {
        enteredFullscreenRef.current = false
      }
      setIsFullscreen(
        Boolean(fsEl && container && (fsEl === container || container.contains(fsEl))),
      )
    }
    document.addEventListener('fullscreenchange', syncFullscreen)
    return () => document.removeEventListener('fullscreenchange', syncFullscreen)
  }, [])

  useEffect(() => {
    if (open || typeof document === 'undefined') return
    const container = containerRef.current
    if (
      enteredFullscreenRef.current &&
      container !== null &&
      document.fullscreenElement === container &&
      typeof document.exitFullscreen === 'function'
    ) {
      enteredFullscreenRef.current = false
      void document.exitFullscreen().catch(() => {})
    }
    setIsFullscreen(false)
  }, [open])

  useEffect(() => {
    return () => {
      cancelPendingFrame()
      clearInfoTimers()
      if (copyResetTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(copyResetTimerRef.current)
        copyResetTimerRef.current = null
      }
      const container = containerRef.current
      if (
        typeof document !== 'undefined' &&
        enteredFullscreenRef.current &&
        container !== null &&
        document.fullscreenElement === container &&
        typeof document.exitFullscreen === 'function'
      ) {
        enteredFullscreenRef.current = false
        void document.exitFullscreen().catch(() => {})
      }
    }
  }, [cancelPendingFrame, clearInfoTimers])

  const toggleFullscreen = useCallback(() => {
    if (!fullscreenSupported || typeof document === 'undefined') return
    const container = containerRef.current
    if (!container) return
    if (document.fullscreenElement) {
      if (typeof document.exitFullscreen === 'function') {
        void document.exitFullscreen().catch(() => {
          enteredFullscreenRef.current = false
          setIsFullscreen(false)
        })
      }
    } else if (typeof container.requestFullscreen === 'function') {
      void container
        .requestFullscreen()
        .then(() => {
          enteredFullscreenRef.current = true
        })
        .catch(() => {
          enteredFullscreenRef.current = false
          setIsFullscreen(false)
        })
    }
  }, [fullscreenSupported])

  const stepPrev = useCallback(() => {
    if (items.length <= 1) return
    onIndexChange((safeIndex - 1 + items.length) % items.length)
  }, [items.length, onIndexChange, safeIndex])

  const stepNext = useCallback(() => {
    if (items.length <= 1) return
    onIndexChange((safeIndex + 1) % items.length)
  }, [items.length, onIndexChange, safeIndex])

  const zoomIn = useCallback(() => {
    applyZoom((prev) => ZOOM_STEPS.find((s) => s > prev + 0.001) ?? MAX_ZOOM)
  }, [applyZoom])

  const zoomOut = useCallback(() => {
    applyZoom((prev) => {
      const lower = [...ZOOM_STEPS].reverse().find((s) => s < prev - 0.001)
      return lower ?? MIN_ZOOM
    })
  }, [applyZoom])

  const resetZoom = useCallback(() => {
    setView({ zoom: 1, offset: { x: 0, y: 0 } })
  }, [])

  useEffect(() => {
    const el = stageRef.current
    if (!open || !el || !isZoomable) return
    const onWheel = (e: globalThis.WheelEvent) => {
      e.preventDefault()
      const rawFactor = e.ctrlKey
        ? Math.exp(-e.deltaY * 0.01)
        : e.deltaY < 0
          ? 1.15
          : 1 / 1.15
      const factor = clampValue(rawFactor, 0.5, 2)
      const focal = getStageFocalPoint(e.clientX, e.clientY)
      applyZoom((prev) => prev * factor, focal)
    }
    el.addEventListener('wheel', onWheel, { passive: false })
    return () => el.removeEventListener('wheel', onWheel)
  }, [open, isZoomable, applyZoom, getStageFocalPoint])

  const handlePointerDown = useCallback(
    (e: PointerEvent<HTMLDivElement>) => {
      if (e.pointerType === 'mouse' && e.button !== 0) return
      if (isInteractiveTarget(e.target)) return

      measureStageGeometry()
      const pointers = activePointersRef.current
      pointers.set(e.pointerId, { x: e.clientX, y: e.clientY })

      if (isZoomable && pointers.size === 2) {
        cancelPendingFrame()
        panRef.current = null
        swipeRef.current = null
        setIsPanning(false)
        setIsSwiping(false)
        setSwipeX(0)

        const pts = Array.from(pointers.values())
        const p1 = pts[0]
        const p2 = pts[1]
        const startDistance = Math.max(Math.hypot(p2.x - p1.x, p2.y - p1.y), 1)
        const startMid = getStageFocalPoint((p1.x + p2.x) / 2, (p1.y + p2.y) / 2, true)

        pinchRef.current = {
          startDistance,
          startZoom: viewRef.current.zoom,
          startOffset: viewRef.current.offset,
          startMid,
        }
        setIsPinching(true)
        suppressClickRef.current = true
        try {
          e.currentTarget.setPointerCapture(e.pointerId)
        } catch {
          // Synthetic pointer events may not support capture.
        }
        return
      }

      if (isZoomable && viewRef.current.zoom > 1 && pointers.size === 1) {
        try {
          e.currentTarget.setPointerCapture(e.pointerId)
        } catch {
          // Synthetic pointer events may not support capture.
        }
        setIsPanning(true)
        panRef.current = {
          pointerId: e.pointerId,
          x: e.clientX,
          y: e.clientY,
          ox: viewRef.current.offset.x,
          oy: viewRef.current.offset.y,
          moved: false,
        }
        return
      }

      if (canSwipe && viewRef.current.zoom <= 1 && pointers.size === 1) {
        const now = performance.now()
        swipeRef.current = {
          pointerId: e.pointerId,
          startX: e.clientX,
          startY: e.clientY,
          startTime: now,
          lastX: e.clientX,
          lastTime: now,
          vx: 0,
          dx: 0,
          locked: 'pending',
        }
      }
    },
    [cancelPendingFrame, canSwipe, getStageFocalPoint, isZoomable, measureStageGeometry],
  )

  const handlePointerMove = useCallback(
    (e: PointerEvent<HTMLDivElement>) => {
      const pointers = activePointersRef.current
      if (pointers.has(e.pointerId)) {
        pointers.set(e.pointerId, { x: e.clientX, y: e.clientY })
      }

      if (pinchRef.current && pointers.size >= 2) {
        const pts = Array.from(pointers.values())
        const p1 = pts[0]
        const p2 = pts[1]
        const currDist = Math.hypot(p2.x - p1.x, p2.y - p1.y)
        const currMid = getStageFocalPoint((p1.x + p2.x) / 2, (p1.y + p2.y) / 2, true)
        const { startDistance, startZoom, startOffset, startMid } = pinchRef.current

        const nextZoom = clampZoom(startZoom * (currDist / startDistance))
        if (nextZoom <= 1) {
          scheduleFrameUpdate({ view: { zoom: nextZoom, offset: { x: 0, y: 0 } } })
        } else {
          const ratio = nextZoom / startZoom
          const rawX = currMid.x - (startMid.x - startOffset.x) * ratio
          const rawY = currMid.y - (startMid.y - startOffset.y) * ratio
          scheduleFrameUpdate({
            view: {
              zoom: nextZoom,
              offset: clampOffset(rawX, rawY, nextZoom, true),
            },
          })
        }
        return
      }

      if (panRef.current && panRef.current.pointerId === e.pointerId) {
        const dx = e.clientX - panRef.current.x
        const dy = e.clientY - panRef.current.y
        if (Math.abs(dx) > 3 || Math.abs(dy) > 3) {
          panRef.current.moved = true
          suppressClickRef.current = true
        }
        const currentZoom = pendingFrameRef.current?.view?.zoom ?? viewRef.current.zoom
        const nextOffset = clampOffset(
          panRef.current.ox + dx,
          panRef.current.oy + dy,
          currentZoom,
          true,
        )
        scheduleFrameUpdate({ view: { zoom: currentZoom, offset: nextOffset } })
        return
      }

      if (swipeRef.current && swipeRef.current.pointerId === e.pointerId) {
        const s = swipeRef.current
        if (s.locked === 'vertical') return

        const dx = e.clientX - s.startX
        const dy = e.clientY - s.startY

        if (s.locked === 'pending') {
          if (Math.abs(dy) >= 8 && Math.abs(dy) > Math.abs(dx)) {
            s.locked = 'vertical'
            return
          }
          if (Math.abs(dx) >= 6 && Math.abs(dx) >= Math.abs(dy)) {
            s.locked = 'horizontal'
            suppressClickRef.current = true
            setIsSwiping(true)
            try {
              e.currentTarget.setPointerCapture(e.pointerId)
            } catch {
              // Synthetic pointer events may not support capture.
            }
          } else {
            return
          }
        }

        const now = performance.now()
        const dt = now - s.lastTime
        if (dt > 0) {
          s.vx = (e.clientX - s.lastX) / dt
        }
        s.lastX = e.clientX
        s.lastTime = now
        s.dx = dx
        scheduleFrameUpdate({ swipeX: dx })
      }
    },
    [clampOffset, getStageFocalPoint, scheduleFrameUpdate],
  )

  const finishPointer = useCallback(
    (e: PointerEvent<HTMLDivElement>, cancelled: boolean) => {
      const pointers = activePointersRef.current
      pointers.delete(e.pointerId)

      try {
        if (e.currentTarget.hasPointerCapture(e.pointerId)) {
          e.currentTarget.releasePointerCapture(e.pointerId)
        }
      } catch {
        // Ignore capture release errors on detached or synthetic pointers.
      }

      if (pinchRef.current) {
        if (pointers.size < 2) {
          const pendingView = pendingFrameRef.current?.view
          cancelPendingFrame()
          if (pendingView) {
            viewRef.current = pendingView
            setView(pendingView)
          }
          pinchRef.current = null
          setIsPinching(false)
          if (!cancelled && pointers.size === 1 && viewRef.current.zoom > 1) {
            const remaining = Array.from(pointers.entries())[0]
            if (remaining) {
              const [remId, remPt] = remaining
              panRef.current = {
                pointerId: remId,
                x: remPt.x,
                y: remPt.y,
                ox: viewRef.current.offset.x,
                oy: viewRef.current.offset.y,
                moved: true,
              }
              setIsPanning(true)
            }
          }
        }
        return
      }

      if (panRef.current && panRef.current.pointerId === e.pointerId) {
        const pendingView = pendingFrameRef.current?.view
        cancelPendingFrame()
        if (pendingView) {
          viewRef.current = pendingView
          setView(pendingView)
        }
        if (panRef.current.moved) {
          suppressClickRef.current = true
        }
        panRef.current = null
        setIsPanning(false)
        return
      }

      if (swipeRef.current && swipeRef.current.pointerId === e.pointerId) {
        cancelPendingFrame()
        const s = swipeRef.current
        swipeRef.current = null
        setIsSwiping(false)

        if (!cancelled && s.locked === 'horizontal') {
          const now = performance.now()
          const elapsed = Math.max(1, now - s.startTime)
          const avgVelocity = Math.abs(s.dx) / elapsed
          const recentVelocity =
            now - s.lastTime < 120 && Math.sign(s.vx) === Math.sign(s.dx)
              ? Math.abs(s.vx)
              : 0
          const velocity = Math.max(avgVelocity, recentVelocity)
          const shouldNavigate =
            Math.abs(s.dx) >= SWIPE_DISTANCE_THRESHOLD ||
            (Math.abs(s.dx) >= SWIPE_MIN_FLICK_DISTANCE &&
              velocity >= SWIPE_VELOCITY_THRESHOLD)

          setSwipeX(0)
          if (shouldNavigate) {
            if (s.dx < 0) {
              stepNext()
            } else {
              stepPrev()
            }
          }
        } else {
          setSwipeX(0)
        }
      }
    },
    [cancelPendingFrame, stepNext, stepPrev],
  )

  const handlePointerUp = useCallback(
    (e: PointerEvent<HTMLDivElement>) => finishPointer(e, false),
    [finishPointer],
  )

  const handlePointerCancel = useCallback(
    (e: PointerEvent<HTMLDivElement>) => finishPointer(e, true),
    [finishPointer],
  )

  const handleDoubleClick = useCallback(
    (e: MouseEvent<HTMLDivElement>) => {
      if (!isZoomable || isInteractiveTarget(e.target)) return
      if (viewRef.current.zoom > 1.05) {
        resetZoom()
      } else {
        const focal = getStageFocalPoint(e.clientX, e.clientY)
        applyZoom(2, focal)
      }
    },
    [applyZoom, getStageFocalPoint, isZoomable, resetZoom],
  )

  useEffect(() => {
    if (!open) return
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (isComposingKey(e)) return
      const target = e.target as HTMLElement | null
      const targetTag = target?.tagName
      if (
        targetTag === 'VIDEO' ||
        targetTag === 'INPUT' ||
        targetTag === 'TEXTAREA' ||
        targetTag === 'SELECT' ||
        target?.isContentEditable
      ) {
        return
      }

      if (isZoomable && zoom > 1 && e.shiftKey) {
        if (e.key === 'ArrowLeft') {
          e.preventDefault()
          setView((prev) => ({
            zoom: prev.zoom,
            offset: clampOffset(prev.offset.x + 40, prev.offset.y, prev.zoom),
          }))
          return
        }
        if (e.key === 'ArrowRight') {
          e.preventDefault()
          setView((prev) => ({
            zoom: prev.zoom,
            offset: clampOffset(prev.offset.x - 40, prev.offset.y, prev.zoom),
          }))
          return
        }
        if (e.key === 'ArrowUp') {
          e.preventDefault()
          setView((prev) => ({
            zoom: prev.zoom,
            offset: clampOffset(prev.offset.x, prev.offset.y + 40, prev.zoom),
          }))
          return
        }
        if (e.key === 'ArrowDown') {
          e.preventDefault()
          setView((prev) => ({
            zoom: prev.zoom,
            offset: clampOffset(prev.offset.x, prev.offset.y - 40, prev.zoom),
          }))
          return
        }
      }

      if (e.key === 'ArrowLeft') {
        e.preventDefault()
        stepPrev()
      } else if (e.key === 'ArrowRight') {
        e.preventDefault()
        stepNext()
      } else if (isZoomable && (e.key === '+' || e.key === '=')) {
        e.preventDefault()
        zoomIn()
      } else if (isZoomable && e.key === '-') {
        e.preventDefault()
        zoomOut()
      } else if (isZoomable && e.key === '0') {
        e.preventDefault()
        resetZoom()
      } else if (
        fullscreenSupported &&
        !e.metaKey &&
        !e.ctrlKey &&
        !e.altKey &&
        (e.key === 'f' || e.key === 'F')
      ) {
        e.preventDefault()
        toggleFullscreen()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [
    open,
    isZoomable,
    zoom,
    clampOffset,
    stepPrev,
    stepNext,
    zoomIn,
    zoomOut,
    resetZoom,
    fullscreenSupported,
    toggleFullscreen,
  ])

  if (!current) return null

  const stageTransform =
    isZoomable && zoom !== 1
      ? `translate3d(${offset.x}px, ${offset.y}px, 0) scale(${zoom})`
      : swipeX !== 0
        ? `translate3d(${swipeX}px, 0, 0)`
        : isZoomable
          ? 'translate3d(0px, 0px, 0) scale(1)'
          : 'translate3d(0px, 0px, 0)'

  const hasInfoData = Boolean(current.caption || infoRows.length > 0)
  const hasBottomMeta =
    showBottomMeta && Boolean(current.caption || (current.meta && current.meta.length > 0))
  const copyAllPayload = [
    current.alt,
    ...(current.caption ? [current.caption] : []),
    ...infoRows.map((entry) => `${entry.label}: ${entry.value}`),
  ].join('\n')

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="larry-overlay-backdrop fixed inset-0 z-50 bg-background/94" />
        <Dialog.Content
          ref={containerRef}
          tabIndex={-1}
          onOpenAutoFocus={(event) => {
            event.preventDefault()
            containerRef.current?.focus({ preventScroll: true })
          }}
          aria-describedby={undefined}
          data-slot="media-lightbox"
          data-fullscreen={isFullscreen ? 'true' : 'false'}
          data-slide-kind={current.kind}
          className="larry-dialog-surface fixed inset-0 z-50 flex flex-col justify-between overflow-hidden overscroll-contain p-4 text-foreground outline-none sm:p-6"
        >
          <Dialog.Title className="sr-only">{current.alt}</Dialog.Title>
          <div role="status" aria-live="polite" className="sr-only">
            {open && !isInteracting
              ? `${safeIndex + 1} / ${items.length} · ${current.alt}${
                  isZoomable ? ` · ${Math.round(zoom * 100)}%` : ''
                }`
              : ''}
          </div>

          {/* Full-Viewport Interactive Media Stage (sits behind floating chrome so zoom expands freely) */}
          <div
            ref={stageRef}
            data-slot="media-lightbox-stage"
            onPointerDown={handlePointerDown}
            onPointerMove={handlePointerMove}
            onPointerUp={handlePointerUp}
            onPointerCancel={handlePointerCancel}
            onDoubleClick={handleDoubleClick}
            onClick={(e) => {
              if (suppressClickRef.current) {
                suppressClickRef.current = false
                return
              }
              if (e.target === e.currentTarget && zoom <= 1 && !isInteracting) {
                onOpenChange(false)
              }
            }}
            className={`absolute inset-0 z-0 flex items-center justify-center overflow-hidden px-4 pt-18 select-none sm:px-14 ${
              hasBottomMeta ? 'pb-32' : 'pb-24'
            } ${
              isZoomable
                ? zoom > 1
                  ? isPanning
                    ? 'cursor-grabbing touch-none'
                    : 'cursor-grab touch-none'
                  : isSwiping
                    ? 'cursor-grabbing touch-none'
                    : 'cursor-zoom-in touch-none'
                : canSwipe
                  ? isSwiping
                    ? 'cursor-grabbing touch-pan-y'
                    : 'cursor-grab touch-pan-y'
                  : 'cursor-pointer'
            }`}
          >
            <div
              ref={transformRef}
              data-slot="media-lightbox-transform"
              data-zoom={zoom.toFixed(2)}
              style={{ transform: stageTransform }}
              className={`flex shrink-0 items-center justify-center motion-reduce:transition-none ${
                isInteracting
                  ? 'transition-none will-change-transform'
                  : 'transition-transform duration-200 ease-[var(--ease-spring-soft)]'
              }`}
            >
              {current.kind === 'html' ? (
                current.renderVisual && !current.html ? (
                  current.renderVisual('stage')
                ) : (
                  <div
                    data-slot="media-lightbox-html-stage"
                    className="h-[min(680px,74dvh)] max-h-[74dvh] w-[min(920px,90vw)] overflow-hidden rounded-2xl border border-border bg-card shadow-xl"
                  >
                    <iframe
                      key={current.id}
                      tabIndex={-1}
                      title={current.alt}
                      sandbox=""
                      srcDoc={current.html ?? ''}
                      className="h-full w-full border-0 bg-card"
                    />
                  </div>
                )
              ) : current.kind === 'document' ? (
                current.renderVisual ? (
                  current.renderVisual('stage')
                ) : current.src ? (
                  <div
                    data-slot="media-lightbox-document-stage"
                    className="flex h-[min(680px,74dvh)] max-h-[74dvh] w-[min(860px,90vw)] flex-col overflow-hidden rounded-2xl border border-border bg-card shadow-xl"
                  >
                    <div className="flex items-center justify-between gap-3 border-b border-border bg-muted/40 px-4 py-2.5">
                      <div className="flex min-w-0 items-center gap-2">
                        <RiFileTextLine
                          className="size-4 shrink-0 text-muted-foreground"
                          aria-hidden
                        />
                        <span className="truncate text-xs font-medium text-foreground">
                          {current.alt}
                        </span>
                        {current.dimensions ? (
                          <span className="shrink-0 font-mono text-[11px] tabular-nums text-muted-foreground">
                            {current.dimensions}
                          </span>
                        ) : null}
                      </div>
                      {onDownload ? (
                        <button
                          type="button"
                          onClick={() => onDownload(current)}
                          className="inline-flex h-7 shrink-0 cursor-pointer items-center gap-1.5 rounded-full border border-border bg-card px-2.5 text-xs font-medium text-foreground transition-[background-color,transform] hover:bg-accent enabled:active:scale-[0.96] disabled:cursor-not-allowed"
                        >
                          <RiDownload2Line className="size-3.5" aria-hidden />
                          <span>Download</span>
                        </button>
                      ) : current.downloadUrl ? (
                        <a
                          href={current.downloadUrl}
                          download
                          className="inline-flex h-7 shrink-0 cursor-pointer items-center gap-1.5 rounded-full border border-border bg-card px-2.5 text-xs font-medium text-foreground transition-[background-color,transform] hover:bg-accent"
                        >
                          <RiDownload2Line className="size-3.5" aria-hidden />
                          <span>Download</span>
                        </a>
                      ) : null}
                    </div>
                    <iframe
                      key={current.id}
                      tabIndex={-1}
                      title={current.alt}
                      sandbox=""
                      src={current.src}
                      className="min-h-0 w-full flex-1 border-0 bg-background"
                    />
                  </div>
                ) : (
                  <div
                    data-slot="media-lightbox-document-stage"
                    className="flex w-[min(460px,88vw)] flex-col items-center gap-4 rounded-2xl border border-border bg-card p-8 text-center shadow-xl"
                  >
                    <div className="flex size-14 items-center justify-center rounded-2xl border border-border bg-muted text-foreground">
                      <RiFileTextLine className="size-7" aria-hidden />
                    </div>
                    <div className="space-y-1">
                      <p className="text-sm font-semibold text-foreground">{current.alt}</p>
                      {current.caption ? (
                        <p className="text-xs text-muted-foreground">{current.caption}</p>
                      ) : null}
                    </div>
                    {onDownload ? (
                      <button
                        type="button"
                        onClick={() => onDownload(current)}
                        className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-full border border-border bg-background px-3.5 text-xs font-medium text-foreground transition-[background-color,transform] hover:bg-accent enabled:active:scale-[0.96] disabled:cursor-not-allowed"
                      >
                        <RiDownload2Line className="size-3.5" aria-hidden />
                        <span>Download</span>
                      </button>
                    ) : current.downloadUrl ? (
                      <a
                        href={current.downloadUrl}
                        download
                        className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-full border border-border bg-background px-3.5 text-xs font-medium text-foreground transition-[background-color,transform] hover:bg-accent"
                      >
                        <RiDownload2Line className="size-3.5" aria-hidden />
                        <span>Download</span>
                      </a>
                    ) : null}
                  </div>
                )
              ) : current.kind === 'custom' ? (
                <div
                  data-slot="media-lightbox-custom-stage"
                  className="flex max-h-[74dvh] max-w-[90vw] items-center justify-center"
                >
                  {current.renderVisual?.('stage')}
                </div>
              ) : current.renderVisual ? (
                current.renderVisual('stage')
              ) : current.kind === 'video' ? (
                <video
                  key={current.id}
                  src={current.src}
                  controls
                  className="max-h-[72dvh] max-w-[min(88vw,calc(100vw-3rem))] rounded-2xl border border-border bg-card shadow-xl sm:max-w-[min(88vw,calc(100vw-7rem))]"
                />
              ) : (
                <img
                  src={current.src}
                  alt={current.alt}
                  draggable={false}
                  decoding="async"
                  className="larry-media-frame max-h-[72dvh] max-w-[min(88vw,calc(100vw-3rem))] rounded-2xl object-contain shadow-xl sm:max-w-[min(88vw,calc(100vw-7rem))]"
                />
              )}
            </div>
          </div>

          {/* Floating Top Bar */}
          <header className="pointer-events-none relative z-20 flex items-center justify-between gap-3">
            <div className="pointer-events-auto flex min-w-0 items-center gap-2.5">
              <span className="shrink-0 rounded-full border border-border bg-card/95 px-2.5 py-1 font-mono text-xs font-medium tabular-nums shadow-xs">
                {safeIndex + 1} / {items.length}
              </span>
              <span className="truncate rounded-full bg-card/95 px-2 py-0.5 text-sm font-medium text-foreground">
                {current.alt}
              </span>
              {current.dimensions ? (
                <span className="hidden font-mono text-xs tabular-nums text-muted-foreground sm:inline">
                  {current.dimensions}
                </span>
              ) : null}
            </div>

            <div className="pointer-events-auto flex shrink-0 items-center gap-1.5">
              {isZoomable ? (
                <div className="hidden items-center gap-0.5 rounded-full border border-border bg-card/95 px-1 py-1 shadow-xs sm:flex sm:gap-1 sm:px-1.5">
                  <button
                    type="button"
                    aria-label="Zoom out"
                    disabled={zoom <= MIN_ZOOM + 0.001}
                    onClick={zoomOut}
                    className="touch-target-44 inline-flex size-7 cursor-pointer items-center justify-center rounded-full text-muted-foreground transition-[background-color,color,transform] hover:bg-accent hover:text-foreground enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-35"
                  >
                    <RiSubtractLine className="size-3.5" aria-hidden />
                  </button>
                  <button
                    type="button"
                    aria-label="Reset zoom"
                    onClick={resetZoom}
                    className="touch-target-44 min-w-11 cursor-pointer rounded-full px-1.5 py-0.5 font-mono text-xs tabular-nums text-foreground transition-[background-color,transform] hover:bg-accent enabled:active:scale-[0.96] disabled:cursor-not-allowed"
                  >
                    {Math.round(zoom * 100)}%
                  </button>
                  <button
                    type="button"
                    aria-label="Zoom in"
                    disabled={zoom >= MAX_ZOOM - 0.001}
                    onClick={zoomIn}
                    className="touch-target-44 inline-flex size-7 cursor-pointer items-center justify-center rounded-full text-muted-foreground transition-[background-color,color,transform] hover:bg-accent hover:text-foreground enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-35"
                  >
                    <RiAddLine className="size-3.5" aria-hidden />
                  </button>
                </div>
              ) : null}

              {fullscreenSupported ? (
                <button
                  type="button"
                  aria-label={isFullscreen ? 'Exit fullscreen' : 'Enter fullscreen'}
                  aria-pressed={isFullscreen}
                  onClick={toggleFullscreen}
                  className="touch-target-44 inline-flex size-9 cursor-pointer items-center justify-center rounded-full border border-border bg-card/95 text-foreground shadow-xs transition-[background-color,transform] hover:bg-accent enabled:active:scale-[0.96] disabled:cursor-not-allowed"
                >
                  {isFullscreen ? (
                    <RiFullscreenExitLine className="size-4" aria-hidden />
                  ) : (
                    <RiFullscreenLine className="size-4" aria-hidden />
                  )}
                </button>
              ) : null}

              {hasInfoData ? (
                <Popover.Root open={infoOpen} onOpenChange={handleInfoOpenChange}>
                  <Popover.Anchor asChild>
                    <button
                      ref={infoTriggerRef}
                      type="button"
                      data-slot="media-lightbox-info-trigger"
                      aria-label={resolvedInfoLabels.infoTrigger}
                      aria-expanded={infoOpen}
                      aria-haspopup="dialog"
                      onPointerEnter={handleInfoPointerEnter}
                      onPointerLeave={handleInfoPointerLeave}
                      onClick={handleInfoTriggerClick}
                      className={`touch-target-44 inline-flex size-9 cursor-pointer items-center justify-center rounded-full border shadow-xs transition-[background-color,border-color,color,transform] enabled:active:scale-[0.96] disabled:cursor-not-allowed ${
                        infoOpen
                          ? 'border-primary/45 bg-primary/10 text-primary'
                          : 'border-border bg-card/95 text-foreground hover:bg-accent'
                      }`}
                    >
                      <RiInformationLine className="size-4" aria-hidden />
                    </button>
                  </Popover.Anchor>
                  <Popover.Portal container={containerRef.current ?? undefined}>
                    <Popover.Content
                      {...NON_INPUT_POPOVER_FOCUS_PROPS}
                      data-slot="media-lightbox-info-panel"
                      align="end"
                      side="bottom"
                      sideOffset={10}
                      collisionPadding={16}
                      onCloseAutoFocus={(event) => {
                        event.preventDefault()
                        infoTriggerRef.current?.focus({ preventScroll: true })
                      }}
                      onEscapeKeyDown={() => {
                        if (!infoOpen) {
                          onOpenChange(false)
                        }
                      }}
                      onPointerDownOutside={(event) => {
                        if (infoTriggerRef.current?.contains(event.target as Node)) {
                          event.preventDefault()
                        }
                      }}
                      onPointerEnter={handleInfoPointerEnter}
                      onPointerLeave={handleInfoPointerLeave}
                      className="console-popover-surface relative z-[60] w-[288px] max-w-[calc(100vw-2rem)] rounded-[var(--r-popover,14px)] border border-border bg-popover p-0 text-popover-foreground shadow-xl outline-none"
                    >
                      <Popover.Arrow asChild width={14} height={7}>
                        <svg
                          viewBox="0 0 14 7"
                          aria-hidden="true"
                          className="block overflow-visible"
                        >
                          <polygon points="0,-0.5 14,-0.5 14,1 7,7 0,1" className="fill-popover" />
                          <polyline
                            points="0,0.5 7,6.8 14,0.5"
                            fill="none"
                            className="stroke-border"
                            strokeWidth={1}
                            strokeLinejoin="round"
                          />
                        </svg>
                      </Popover.Arrow>
                      <div className="flex items-start justify-between gap-2 border-b border-border/70 px-3 py-2">
                        <div className="min-w-0 flex-1">
                          <p className="select-text break-all text-xs font-semibold leading-snug text-foreground">
                            {current.alt}
                          </p>
                          {current.caption ? (
                            <p className="mt-0.5 select-text text-[11px] leading-snug text-muted-foreground">
                              {current.caption}
                            </p>
                          ) : null}
                        </div>
                        <button
                          type="button"
                          data-slot="media-lightbox-info-copy-all"
                          onClick={() => copyInfoText(copyAllPayload, '__all__')}
                          className="inline-flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-md border border-border bg-card px-2 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:cursor-not-allowed"
                        >
                          {copiedKey === '__all__' ? (
                            <>
                              <RiCheckLine
                                className="size-3 text-status-teal"
                                aria-hidden="true"
                              />
                              <span className="text-status-teal">
                                {resolvedInfoLabels.copied}
                              </span>
                            </>
                          ) : (
                            <>
                              <RiFileCopyLine className="size-3" aria-hidden="true" />
                              <span>{resolvedInfoLabels.copyAll}</span>
                            </>
                          )}
                        </button>
                      </div>
                      {standardInfoRows.length > 0 ? (
                        <dl
                          ref={infoListScrollRef}
                          className="max-h-[min(280px,46dvh)] overflow-y-auto overscroll-contain px-3 py-1.5"
                        >
                          {standardInfoRows.map((entry, idx) => {
                            const rowKey = `${idx}:${entry.label}`
                            const isCopied = copiedKey === rowKey
                            return (
                              <div
                                key={rowKey}
                                className="group/row flex items-start justify-between gap-2 py-1 text-xs"
                              >
                                <dt className="w-[60px] shrink-0 pt-px text-[11px] text-muted-foreground">
                                  {entry.label}
                                </dt>
                                <dd className="flex min-w-0 flex-1 items-start justify-end gap-1 text-right">
                                  <span
                                    className={
                                      entry.mono
                                        ? 'min-w-0 select-text break-all font-mono text-[11px] font-medium tabular-nums text-foreground'
                                        : 'min-w-0 select-text break-words text-[11.5px] font-medium text-foreground'
                                    }
                                  >
                                    {entry.value}
                                  </span>
                                  <button
                                    type="button"
                                    data-slot="media-lightbox-info-copy-row"
                                    aria-label={`${resolvedInfoLabels.copyValue} ${entry.label}`}
                                    onClick={() => copyInfoText(entry.value, rowKey)}
                                    className={`mt-px inline-flex size-5 shrink-0 cursor-pointer items-center justify-center rounded transition-[background-color,color,opacity] delay-0 ${
                                      isCopied
                                        ? 'bg-status-teal-bg text-status-teal opacity-100'
                                        : 'text-muted-foreground/80 opacity-0 hover:bg-accent hover:text-foreground group-hover/row:opacity-100 group-hover/row:delay-[90ms] focus-visible:opacity-100 focus-visible:delay-0 [@media(hover:none)]:opacity-70'
                                    }`}
                                  >
                                    {isCopied ? (
                                      <RiCheckLine className="size-3" aria-hidden="true" />
                                    ) : (
                                      <RiFileCopyLine className="size-3" aria-hidden="true" />
                                    )}
                                  </button>
                                </dd>
                              </div>
                            )
                          })}
                        </dl>
                      ) : null}
                      {pathInfoRows.length > 0 ? (
                        <div
                          data-slot="media-lightbox-info-path-section"
                          className="rounded-b-[calc(var(--r-popover,14px)-1px)] border-t border-border/70 bg-muted/45 px-3 py-2"
                        >
                          <div className="space-y-1.5">
                            {pathInfoRows.map((entry, idx) => {
                              const rowKey = `path:${idx}:${entry.label}`
                              const isCopied = copiedKey === rowKey
                              return (
                                <div key={rowKey} className="group/path flex flex-col gap-1">
                                  <div className="flex items-center justify-between gap-2">
                                    <span className="text-[10.5px] font-medium text-muted-foreground">
                                      {entry.label}
                                    </span>
                                    <button
                                      type="button"
                                      data-slot="media-lightbox-info-copy-path"
                                      aria-label={`${resolvedInfoLabels.copyValue} ${entry.label}`}
                                      onClick={() => copyInfoText(entry.value, rowKey)}
                                      className={`inline-flex size-5 shrink-0 cursor-pointer items-center justify-center rounded transition-[background-color,color,opacity] delay-0 ${
                                        isCopied
                                          ? 'bg-status-teal-bg text-status-teal opacity-100'
                                          : 'text-muted-foreground/80 opacity-0 hover:bg-accent hover:text-foreground group-hover/path:opacity-100 group-hover/path:delay-[90ms] focus-visible:opacity-100 focus-visible:delay-0 [@media(hover:none)]:opacity-70'
                                      }`}
                                    >
                                      {isCopied ? (
                                        <RiCheckLine className="size-3" aria-hidden="true" />
                                      ) : (
                                        <RiFileCopyLine className="size-3" aria-hidden="true" />
                                      )}
                                    </button>
                                  </div>
                                  <p
                                    data-slot="media-lightbox-info-path-value"
                                    className="max-h-[4.6em] select-text overflow-y-auto overscroll-contain break-all font-mono text-[10.5px] leading-[1.45] text-muted-foreground"
                                  >
                                    {entry.value}
                                  </p>
                                </div>
                              )
                            })}
                          </div>
                        </div>
                      ) : null}
                    </Popover.Content>
                  </Popover.Portal>
                </Popover.Root>
              ) : null}

              {onDownload ? (
                <button
                  type="button"
                  aria-label="Download media"
                  onClick={() => onDownload(current)}
                  className="touch-target-44 inline-flex size-9 cursor-pointer items-center justify-center rounded-full border border-border bg-card/95 text-foreground shadow-xs transition-[background-color,transform] hover:bg-accent enabled:active:scale-[0.96] disabled:cursor-not-allowed"
                >
                  <RiDownload2Line className="size-4" aria-hidden />
                </button>
              ) : current.downloadUrl ? (
                <a
                  href={current.downloadUrl}
                  download
                  aria-label="Download media"
                  className="touch-target-44 inline-flex size-9 cursor-pointer items-center justify-center rounded-full border border-border bg-card/95 text-foreground shadow-xs transition-[background-color,transform] hover:bg-accent active:scale-[0.96]"
                >
                  <RiDownload2Line className="size-4" aria-hidden />
                </a>
              ) : null}

              <Dialog.Close asChild>
                <button
                  type="button"
                  aria-label="Close lightbox"
                  className="touch-target-44 inline-flex size-9 cursor-pointer items-center justify-center rounded-full border border-border bg-card/95 text-foreground shadow-xs transition-[background-color,transform] hover:bg-accent enabled:active:scale-[0.96] disabled:cursor-not-allowed"
                >
                  <RiCloseLine className="size-4.5" aria-hidden />
                </button>
              </Dialog.Close>
            </div>
          </header>

          {/* Floating Prev / Next Controls */}
          {items.length > 1 ? (
            <>
              <div className="absolute top-1/2 left-3 z-20 -translate-y-1/2 sm:left-6">
                <button
                  type="button"
                  aria-label="Previous media"
                  onClick={stepPrev}
                  className="touch-target-44 inline-flex size-10 cursor-pointer items-center justify-center rounded-full border border-border bg-card/95 text-foreground shadow-sm transition-[background-color,transform] hover:bg-accent enabled:active:scale-[0.96] disabled:cursor-not-allowed"
                >
                  <RiArrowLeftSLine className="size-5" aria-hidden />
                </button>
              </div>
              <div className="absolute top-1/2 right-3 z-20 -translate-y-1/2 sm:right-6">
                <button
                  type="button"
                  aria-label="Next media"
                  onClick={stepNext}
                  className="touch-target-44 inline-flex size-10 cursor-pointer items-center justify-center rounded-full border border-border bg-card/95 text-foreground shadow-sm transition-[background-color,transform] hover:bg-accent enabled:active:scale-[0.96] disabled:cursor-not-allowed"
                >
                  <RiArrowRightSLine className="size-5" aria-hidden />
                </button>
              </div>
            </>
          ) : null}

          {/* Floating Bottom Metadata Bar & Thumbnail Rail */}
          <footer className="pointer-events-none relative z-20 flex flex-col items-center gap-2.5">
            {hasBottomMeta ? (
              <div
                data-slot="media-lightbox-meta"
                className="pointer-events-auto flex max-w-3xl flex-wrap items-center justify-center gap-1.5"
              >
                {current.caption ? (
                  <p className="rounded-full border border-border bg-card/95 px-3 py-0.5 text-center text-xs text-muted-foreground shadow-2xs">
                    {current.caption}
                  </p>
                ) : null}
                {current.meta?.map((entry) => (
                  <span
                    key={`${entry.label}:${entry.value}`}
                    className="inline-flex items-center gap-1.5 rounded-full border border-border bg-card/95 px-2.5 py-0.5 text-[11px] shadow-2xs"
                  >
                    <span className="text-muted-foreground">{entry.label}</span>
                    <span
                      className={
                        entry.mono
                          ? 'font-mono font-medium tabular-nums text-foreground'
                          : 'font-medium text-foreground'
                      }
                    >
                      {entry.value}
                    </span>
                  </span>
                ))}
              </div>
            ) : null}
            {items.length > 1 ? (
              <div className="pointer-events-auto flex max-w-full items-center gap-2 overflow-x-auto overscroll-contain rounded-2xl border border-border bg-card/95 p-1.5 shadow-sm">
                {items.map((item, idx) => {
                  const selected = idx === safeIndex
                  return (
                    <button
                      key={item.id}
                      type="button"
                      aria-label={`Inspect ${item.alt}`}
                      aria-current={selected ? 'true' : undefined}
                      onClick={() => onIndexChange(idx)}
                      className={`relative size-12 shrink-0 cursor-pointer overflow-hidden rounded-[10px] border transition-[background-color,border-color,color,box-shadow,opacity,transform] duration-150 delay-0 disabled:cursor-not-allowed ${
                        selected
                          ? 'border-primary ring-2 ring-ring/35'
                          : 'border-border/70 opacity-65 hover:opacity-100 hover:delay-[90ms] focus-visible:opacity-100 focus-visible:delay-0'
                      }`}
                    >
                      {item.renderVisual ? (
                        item.renderVisual('thumb')
                      ) : item.kind === 'video' ? (
                        <div className="flex size-full items-center justify-center bg-muted text-foreground">
                          <RiPlayCircleLine className="size-5" aria-hidden />
                        </div>
                      ) : item.kind === 'html' ? (
                        <div className="flex size-full items-center justify-center bg-muted text-foreground">
                          <RiCodeSSlashLine className="size-5" aria-hidden />
                        </div>
                      ) : item.kind === 'document' ? (
                        <div className="flex size-full items-center justify-center bg-muted text-foreground">
                          <RiFileTextLine className="size-5" aria-hidden />
                        </div>
                      ) : item.kind === 'custom' ? (
                        <div className="flex size-full items-center justify-center bg-muted text-foreground">
                          <RiLayoutMasonryLine className="size-5" aria-hidden />
                        </div>
                      ) : (
                        <img
                          src={item.src}
                          alt=""
                          loading="lazy"
                          decoding="async"
                          className="larry-media-frame size-full rounded-[9px] object-cover"
                        />
                      )}
                    </button>
                  )
                })}
              </div>
            ) : null}
          </footer>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

/* -------------------------------------------------------------------------- */
/* 2. ImagePreview — 9-Step Zoom, Pan, 90deg Rotate & Checkerboard            */
/* -------------------------------------------------------------------------- */

export interface ImagePreviewProps {
  src?: string
  alt: string
  renderVisual?: () => ReactNode
  className?: string
}

export function ImagePreview({
  src,
  alt,
  renderVisual,
  className = '',
}: Readonly<ImagePreviewProps>) {
  const [zoomIdx, setZoomIdx] = useState(3) // 100%
  const [rotation, setRotation] = useState(0)
  const [checkerboard, setCheckerboard] = useState(true)
  const [offset, setOffset] = useState({ x: 0, y: 0 })
  const [dragging, setDragging] = useState(false)
  const dragRef = useRef<{ x: number; y: number; ox: number; oy: number } | null>(null)

  const zoom = ZOOM_STEPS[zoomIdx]

  const setZoomStep = (updater: number | ((idx: number) => number)) => {
    setZoomIdx((prev) => {
      const next = typeof updater === 'function' ? updater(prev) : updater
      const clamped = Math.min(ZOOM_STEPS.length - 1, Math.max(0, next))
      if (ZOOM_STEPS[clamped] <= 1) setOffset({ x: 0, y: 0 })
      return clamped
    })
  }

  const reset = () => {
    setZoomIdx(3)
    setRotation(0)
    setOffset({ x: 0, y: 0 })
  }

  const handlePointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (zoom <= 1 || e.button !== 0) return
    e.currentTarget.setPointerCapture(e.pointerId)
    setDragging(true)
    dragRef.current = { x: e.clientX, y: e.clientY, ox: offset.x, oy: offset.y }
  }

  const handlePointerMove = (e: PointerEvent<HTMLDivElement>) => {
    if (!dragRef.current) return
    setOffset({
      x: dragRef.current.ox + (e.clientX - dragRef.current.x),
      y: dragRef.current.oy + (e.clientY - dragRef.current.y),
    })
  }

  const handlePointerUp = () => {
    dragRef.current = null
    setDragging(false)
  }

  const handleDoubleClick = () => {
    if (zoom > 1) {
      setZoomStep(3)
    } else {
      setZoomStep(6) // 200%
    }
  }

  const handleStageKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    if (isComposingKey(e)) return
    if (zoom > 1) {
      if (e.key === 'ArrowLeft') {
        e.preventDefault()
        setOffset((prev) => ({ ...prev, x: prev.x + 40 }))
        return
      }
      if (e.key === 'ArrowRight') {
        e.preventDefault()
        setOffset((prev) => ({ ...prev, x: prev.x - 40 }))
        return
      }
      if (e.key === 'ArrowUp') {
        e.preventDefault()
        setOffset((prev) => ({ ...prev, y: prev.y + 40 }))
        return
      }
      if (e.key === 'ArrowDown') {
        e.preventDefault()
        setOffset((prev) => ({ ...prev, y: prev.y - 40 }))
        return
      }
    }
    if (e.key === '+' || e.key === '=') {
      e.preventDefault()
      setZoomStep((i) => i + 1)
    } else if (e.key === '-') {
      e.preventDefault()
      setZoomStep((i) => i - 1)
    } else if (e.key === '0') {
      e.preventDefault()
      reset()
    } else if (e.key === 'r' || e.key === 'R') {
      e.preventDefault()
      setRotation((r) => (r + 90) % 360)
    }
  }

  return (
    <div
      data-slot="image-preview"
      className={`relative flex h-[320px] flex-col overflow-hidden rounded-2xl border border-border bg-muted/30 ${className}`}
    >
      <div
        role="region"
        aria-roledescription="zoomable image"
        tabIndex={0}
        aria-label={alt}
        onKeyDown={handleStageKeyDown}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerUp}
        onPointerCancel={handlePointerUp}
        onDoubleClick={handleDoubleClick}
        style={
          checkerboard
            ? {
                backgroundImage:
                  'linear-gradient(45deg, color-mix(in oklab, var(--muted) 75%, transparent) 25%, transparent 25%), linear-gradient(-45deg, color-mix(in oklab, var(--muted) 75%, transparent) 25%, transparent 25%), linear-gradient(45deg, transparent 75%, color-mix(in oklab, var(--muted) 75%, transparent) 75%), linear-gradient(-45deg, transparent 75%, color-mix(in oklab, var(--muted) 75%, transparent) 75%)',
                backgroundSize: '20px 20px',
                backgroundPosition: '0 0, 0 10px, 10px -10px, -10px 0px',
              }
            : undefined
        }
        className={`flex flex-1 items-center justify-center overflow-hidden p-4 select-none outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset ${
          zoom > 1 ? (dragging ? 'cursor-grabbing touch-none' : 'cursor-grab touch-none') : 'cursor-zoom-in'
        }`}
      >
        <div
          style={{
            transform: `translate3d(${offset.x}px, ${offset.y}px, 0) scale(${zoom}) rotate(${rotation}deg)`,
            transition: dragging ? 'none' : 'transform 180ms var(--ease-spring-soft)',
          }}
          className={dragging ? 'will-change-transform' : undefined}
        >
          {renderVisual ? (
            renderVisual()
          ) : (
            <img src={src} alt={alt} draggable={false} className="larry-media-frame max-h-56 max-w-full rounded-xl" />
          )}
        </div>
      </div>

      {/* Floating bottom toolbar */}
      <div className="pointer-events-none absolute inset-x-0 bottom-3 flex justify-center px-3">
        <div className="pointer-events-auto inline-flex items-center gap-1 rounded-full border border-border bg-card/95 px-2 py-1 text-xs shadow-md">
          <button
            type="button"
            aria-label="Zoom out"
            disabled={zoomIdx <= 0}
            onClick={() => setZoomStep((i) => i - 1)}
            className="inline-flex size-7 cursor-pointer items-center justify-center rounded-full text-muted-foreground transition-[background-color,color,transform] hover:bg-accent hover:text-foreground enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-40"
          >
            <RiSubtractLine className="size-3.5" aria-hidden />
          </button>
          <button
            type="button"
            aria-label="Reset zoom to 100%"
            onClick={() => setZoomStep(3)}
            className="min-w-11 cursor-pointer rounded-full px-1 py-0.5 text-center font-mono text-[11px] font-medium tabular-nums text-foreground transition-[background-color,transform] hover:bg-accent enabled:active:scale-[0.96]"
          >
            {Math.round(zoom * 100)}%
          </button>
          <button
            type="button"
            aria-label="Zoom in"
            disabled={zoomIdx >= ZOOM_STEPS.length - 1}
            onClick={() => setZoomStep((i) => i + 1)}
            className="inline-flex size-7 cursor-pointer items-center justify-center rounded-full text-muted-foreground transition-[background-color,color,transform] hover:bg-accent hover:text-foreground enabled:active:scale-[0.96] disabled:cursor-not-allowed disabled:opacity-40"
          >
            <RiAddLine className="size-3.5" aria-hidden />
          </button>

          <span className="mx-0.5 h-3.5 w-px bg-border" aria-hidden />

          <button
            type="button"
            aria-label="Rotate 90 degrees"
            onClick={() => setRotation((r) => (r + 90) % 360)}
            className="inline-flex size-7 cursor-pointer items-center justify-center rounded-full text-muted-foreground transition-[background-color,color,transform] hover:bg-accent hover:text-foreground enabled:active:scale-[0.96]"
          >
            <RiRefreshLine className="size-3.5" aria-hidden />
          </button>
          <button
            type="button"
            aria-label="Toggle transparent checkerboard"
            aria-pressed={checkerboard}
            onClick={() => setCheckerboard((c) => !c)}
            className={`inline-flex size-7 cursor-pointer items-center justify-center rounded-full transition-[background-color,color,transform] enabled:active:scale-[0.96] ${
              checkerboard
                ? 'bg-accent text-foreground'
                : 'text-muted-foreground hover:bg-accent hover:text-foreground'
            }`}
          >
            <RiGridLine className="size-3.5" aria-hidden />
          </button>
          <button
            type="button"
            aria-label="Reset view"
            onClick={reset}
            className="inline-flex size-7 cursor-pointer items-center justify-center rounded-full text-muted-foreground transition-[background-color,color,transform] hover:bg-accent hover:text-foreground enabled:active:scale-[0.96]"
          >
            <RiFocus3Line className="size-3.5" aria-hidden />
          </button>
        </div>
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 3. VersionTimeline — Follow-Latest vs Pin Historical Deliverable           */
/* -------------------------------------------------------------------------- */

export interface DeliverableVersion {
  id: string
  version: number
  label: string
  timestamp: string
  summary: string
}

export interface VersionTimelineProps {
  versions: readonly DeliverableVersion[]
  activeId: string
  followLatest: boolean
  onSelectVersion: (id: string) => void
  onToggleFollowLatest: (follow: boolean) => void
  className?: string
}

export function VersionTimeline({
  versions,
  activeId,
  followLatest,
  onSelectVersion,
  onToggleFollowLatest,
  className = '',
}: Readonly<VersionTimelineProps>) {
  const latestId = versions[versions.length - 1]?.id

  return (
    <div
      data-slot="version-timeline"
      className={`rounded-2xl border border-border bg-card p-3 ${className}`}
    >
      <div className="mb-2.5 flex flex-wrap items-center justify-between gap-2">
        <div className="inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
          <RiHistoryLine className="size-3.5 text-muted-foreground" aria-hidden />
          <span>Version History</span>
          <span className="rounded-full bg-muted px-1.5 py-0.5 font-mono text-[10.5px] tabular-nums text-muted-foreground">
            {versions.length}
          </span>
        </div>

        <button
          type="button"
          aria-pressed={followLatest}
          onClick={() => {
            const next = !followLatest
            onToggleFollowLatest(next)
            if (next && latestId) onSelectVersion(latestId)
          }}
          className={`inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-full border px-2.5 text-[11px] font-medium transition-[background-color,border-color,color,transform] enabled:active:scale-[0.96] ${
            followLatest
              ? 'border-primary/40 bg-primary/10 text-foreground'
              : 'border-border bg-background text-muted-foreground hover:bg-accent hover:text-foreground'
          }`}
        >
          <RiPushpin2Line className="size-3" aria-hidden />
          <span>{followLatest ? 'Following latest' : 'Pinned version'}</span>
        </button>
      </div>

      <div className="flex items-center gap-1.5 overflow-x-auto overscroll-x-contain pb-1">
        {versions.map((ver) => {
          const active = ver.id === activeId
          const isLatest = ver.id === latestId
          return (
            <button
              key={ver.id}
              type="button"
              aria-current={active ? 'step' : undefined}
              onClick={() => {
                onSelectVersion(ver.id)
                onToggleFollowLatest(isLatest)
              }}
              className={`flex shrink-0 cursor-pointer items-center gap-2 rounded-xl border px-2.5 py-1.5 text-left text-xs transition-[background-color,border-color,color,box-shadow,opacity,transform] enabled:active:scale-[0.96] ${
                active
                  ? 'border-primary bg-primary/8 text-foreground shadow-2xs'
                  : 'border-border/80 bg-background text-muted-foreground hover:bg-accent hover:text-foreground'
              }`}
            >
              <span className="font-mono text-[11px] font-semibold tabular-nums">v{ver.version}</span>
              <span className="max-w-28 truncate">{ver.label}</span>
              {isLatest ? (
                <span className="rounded-full bg-success/12 px-1.5 py-0.5 text-[10px] font-medium text-success">
                  Latest
                </span>
              ) : null}
            </button>
          )
        })}
      </div>
    </div>
  )
}

/* -------------------------------------------------------------------------- */
/* 4. AnnotateOverlay — Generic Live Coordinate Pin & Note Contract           */
/* -------------------------------------------------------------------------- */

export interface AnnotationPin {
  id: string
  xPct: number
  yPct: number
  note: string
  resolved?: boolean
}

export interface AnnotateOverlayProps {
  children: ReactNode
  pins: readonly AnnotationPin[]
  onAddPin: (xPct: number, yPct: number) => void
  onUpdatePin: (id: string, patch: Partial<Pick<AnnotationPin, 'note' | 'resolved'>>) => void
  onDeletePin: (id: string) => void
  className?: string
}

export function AnnotateOverlay({
  children,
  pins,
  onAddPin,
  onUpdatePin,
  onDeletePin,
  className = '',
}: Readonly<AnnotateOverlayProps>) {
  const [annotateMode, setAnnotateMode] = useState(true)
  const [showPins, setShowPins] = useState(true)
  const [openPinId, setOpenPinId] = useState<string | null>(null)

  const handleSurfaceClick = (e: MouseEvent<HTMLDivElement>) => {
    if (!annotateMode) return
    const target = e.target as HTMLElement
    if (target.closest('[data-pin-control="true"]')) return
    const rect = e.currentTarget.getBoundingClientRect()
    const xPct = Math.round(((e.clientX - rect.left) / rect.width) * 1000) / 10
    const yPct = Math.round(((e.clientY - rect.top) / rect.height) * 1000) / 10
    onAddPin(Math.min(96, Math.max(4, xPct)), Math.min(94, Math.max(6, yPct)))
  }

  return (
    <div data-slot="annotate-overlay" className={`space-y-2 ${className}`}>
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
        <div className="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            aria-pressed={annotateMode}
            onClick={() => setAnnotateMode((m) => !m)}
            className={`inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-full border px-2.5 text-xs font-medium transition-[background-color,border-color,color,transform] enabled:active:scale-[0.96] ${
              annotateMode
                ? 'border-primary bg-primary text-primary-foreground'
                : 'border-border bg-card text-foreground hover:bg-accent'
            }`}
          >
            <RiMapPin2Line className="size-3.5" aria-hidden />
            <span>{annotateMode ? 'Pin mode active' : 'Enable pin mode'}</span>
          </button>

          {annotateMode ? (
            <button
              type="button"
              onClick={() => onAddPin(50, 50)}
              className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-full border border-border bg-card px-2.5 text-xs font-medium text-foreground transition-[background-color,transform] hover:bg-accent enabled:active:scale-[0.96]"
            >
              <RiAddLine className="size-3.5" aria-hidden />
              <span>Add annotation</span>
            </button>
          ) : null}

          <button
            type="button"
            aria-pressed={showPins}
            onClick={() => setShowPins((s) => !s)}
            className="inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-full border border-border bg-card px-2.5 text-xs tabular-nums text-muted-foreground transition-[background-color,color,transform] hover:bg-accent hover:text-foreground enabled:active:scale-[0.96]"
          >
            {showPins ? (
              <RiEyeLine className="size-3.5" aria-hidden />
            ) : (
              <RiEyeOffLine className="size-3.5" aria-hidden />
            )}
            <span>{showPins ? `${pins.length} pins` : 'Pins hidden'}</span>
          </button>
        </div>

        <span className="text-[11px] text-muted-foreground">
          {annotateMode ? 'Click anywhere on canvas to drop a review pin' : 'Read-only preview'}
        </span>
      </div>

      <div
        onClick={annotateMode ? handleSurfaceClick : undefined}
        className={`relative overflow-hidden rounded-2xl border border-border ${
          annotateMode ? 'cursor-crosshair' : ''
        }`}
      >
        {children}

        {showPins
          ? pins.map((pin, idx) => (
              <div
                key={pin.id}
                data-pin-control="true"
                style={{ left: `${pin.xPct}%`, top: `${pin.yPct}%` }}
                className="absolute z-20 -translate-x-1/2 -translate-y-1/2"
              >
                <Popover.Root
                  open={openPinId === pin.id}
                  onOpenChange={(next) => setOpenPinId(next ? pin.id : null)}
                >
                  <Popover.Trigger asChild>
                    <button
                      type="button"
                      aria-label={`Annotation pin ${idx + 1}`}
                      className={`flex size-6 cursor-pointer items-center justify-center rounded-full border-2 border-card font-mono text-[11px] font-bold tabular-nums shadow-md transition-transform duration-150 delay-0 hover:scale-110 hover:delay-[90ms] enabled:active:scale-[0.96] enabled:active:delay-0 focus-visible:delay-0 ${
                        pin.resolved
                          ? 'bg-success text-success-foreground'
                          : 'bg-primary text-primary-foreground'
                      }`}
                    >
                      {idx + 1}
                    </button>
                  </Popover.Trigger>
                  <Popover.Portal>
                    <Popover.Content
                      sideOffset={8}
                      data-pin-control="true"
                      className="console-popover-surface z-50 w-64 max-w-[calc(100%-2rem)] rounded-2xl border border-border bg-popover p-3 text-popover-foreground shadow-xl outline-none"
                    >
                      <div className="mb-2 flex items-center justify-between text-xs font-medium">
                        <span className="tabular-nums">Pin #{idx + 1}</span>
                        <span className="font-mono text-[10px] tabular-nums text-muted-foreground">
                          {pin.xPct.toFixed(0)}%, {pin.yPct.toFixed(0)}%
                        </span>
                      </div>
                      <textarea
                        rows={2}
                        aria-label={`Pin ${idx + 1} note`}
                        value={pin.note}
                        onChange={(e) => onUpdatePin(pin.id, { note: e.target.value })}
                        placeholder="Describe requested adjustment…"
                        className="w-full resize-none rounded-xl border border-border-control bg-input-surface px-2.5 py-1.5 text-base text-foreground outline-none focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/25 md:text-xs"
                      />
                      <div className="mt-2 flex items-center justify-between gap-2">
                        <button
                          type="button"
                          onClick={() => onUpdatePin(pin.id, { resolved: !pin.resolved })}
                          className="inline-flex h-7 cursor-pointer items-center gap-1 rounded-lg px-2 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                        >
                          <RiCheckboxCircleLine className="size-3.5" aria-hidden />
                          <span>{pin.resolved ? 'Reopen' : 'Resolve'}</span>
                        </button>
                        <button
                          type="button"
                          aria-label={`Delete pin ${idx + 1}`}
                          onClick={() => {
                            onDeletePin(pin.id)
                            setOpenPinId(null)
                          }}
                          className="inline-flex size-7 cursor-pointer items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-destructive/10 hover:text-destructive"
                        >
                          <RiDeleteBinLine className="size-3.5" aria-hidden />
                        </button>
                      </div>
                    </Popover.Content>
                  </Popover.Portal>
                </Popover.Root>
              </div>
            ))
          : null}
      </div>
    </div>
  )
}
