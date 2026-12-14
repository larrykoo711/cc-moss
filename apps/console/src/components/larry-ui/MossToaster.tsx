import {
  RiCheckboxCircleFill,
  RiCloseCircleFill,
  RiErrorWarningFill,
  RiInformationFill,
  RiLoader4Line,
} from '@remixicon/react'
import { Toaster } from 'sonner'

export interface MossToasterProps {
  theme: 'light' | 'dark'
}

const TOAST_ICONS = {
  success: (
    <span className="moss-toast-icon moss-toast-icon-success" aria-hidden="true">
      <RiCheckboxCircleFill className="size-4" />
    </span>
  ),
  error: (
    <span className="moss-toast-icon moss-toast-icon-error" aria-hidden="true">
      <RiCloseCircleFill className="size-4" />
    </span>
  ),
  warning: (
    <span className="moss-toast-icon moss-toast-icon-warning" aria-hidden="true">
      <RiErrorWarningFill className="size-4" />
    </span>
  ),
  info: (
    <span className="moss-toast-icon moss-toast-icon-info" aria-hidden="true">
      <RiInformationFill className="size-4" />
    </span>
  ),
  loading: (
    <span className="moss-toast-icon moss-toast-icon-loading" aria-hidden="true">
      <RiLoader4Line className="size-4 animate-spin" />
    </span>
  ),
}

const TOASTER_OPTIONS = {
  classNames: {
    toast: 'moss-sonner-toast',
    content: 'moss-sonner-content',
    title: 'moss-sonner-title',
    description: 'moss-sonner-description',
    actionButton: 'moss-sonner-action',
    cancelButton: 'moss-sonner-cancel',
    closeButton: 'moss-sonner-close',
  },
}

/**
 * Unified top-center Sonner host following larry-ui toast semantics:
 * - Elevated popover surface (richColors=false) with semantic RemixIcon badges and 3px left rail
 * - Strict top-center positioning with balanced stack gap and unobtrusive close affordance
 */
export function MossToaster({ theme }: Readonly<MossToasterProps>) {
  return (
    <Toaster
      position="top-center"
      theme={theme}
      richColors={false}
      closeButton
      visibleToasts={3}
      gap={10}
      offset={{ top: 14 }}
      mobileOffset={{ top: 12, left: 12, right: 12 }}
      icons={TOAST_ICONS}
      toastOptions={TOASTER_OPTIONS}
    />
  )
}
