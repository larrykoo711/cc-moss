import {
  createContext,
  useContext,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type Dispatch,
  type ReactNode,
  type SetStateAction,
} from 'react'
import type {
  ShellContentPadding,
  ShellContentWidth,
  ShellLayoutMode,
} from './larry-ui/console-shell'

export interface PageChromeState {
  center?: ReactNode
  right?: ReactNode
  layoutMode?: ShellLayoutMode
  contentMaxWidth?: ShellContentWidth
  contentPadding?: ShellContentPadding
}

interface InternalPageChromeState extends PageChromeState {
  _owner?: symbol
}

interface PageChromeContextValue {
  chrome: InternalPageChromeState
  setChrome: Dispatch<SetStateAction<InternalPageChromeState>>
}

const PageChromeContext = createContext<PageChromeContextValue | null>(null)

export function PageChromeProvider({ children }: Readonly<{ children: ReactNode }>) {
  const [chrome, setChrome] = useState<InternalPageChromeState>({})
  const value = useMemo(() => ({ chrome, setChrome }), [chrome])
  return <PageChromeContext.Provider value={value}>{children}</PageChromeContext.Provider>
}

export function usePageChromeState(): PageChromeState {
  return useContext(PageChromeContext)?.chrome ?? {}
}

/**
 * Lets the active page declaratively project Header tabs (`center`), Header actions
 * (`right`), and workspace scroll/width layout (`layoutMode`, `contentMaxWidth`).
 * Uses `useLayoutEffect` for both setup and owner-guarded cleanup so an outgoing page
 * can NEVER wipe out an incoming page's Header tabs during route transitions.
 */
export function usePageChrome(config: PageChromeState) {
  const ctx = useContext(PageChromeContext)
  const setChrome = ctx?.setChrome
  const ownerRef = useRef<symbol | null>(null)
  if (ownerRef.current === null) {
    ownerRef.current = Symbol('page-chrome')
  }
  const { center, right, layoutMode, contentMaxWidth, contentPadding } = config

  useLayoutEffect(() => {
    if (!setChrome) return
    const owner = ownerRef.current!
    setChrome((prev) => {
      if (
        prev._owner === owner &&
        prev.center === center &&
        prev.right === right &&
        prev.layoutMode === layoutMode &&
        prev.contentMaxWidth === contentMaxWidth &&
        prev.contentPadding === contentPadding
      ) {
        return prev
      }
      return { _owner: owner, center, right, layoutMode, contentMaxWidth, contentPadding }
    })
  }, [setChrome, center, right, layoutMode, contentMaxWidth, contentPadding])

  useLayoutEffect(() => {
    if (!setChrome) return
    const owner = ownerRef.current!
    return () => {
      setChrome((prev) => (prev._owner === owner ? {} : prev))
    }
  }, [setChrome])
}
