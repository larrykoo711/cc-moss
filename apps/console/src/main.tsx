import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './styles/tokens.css'
import { App } from './App'
import { getCachedCsrfToken, isDemoMode } from './lib/api'
import { installClientTelemetry } from './lib/telemetry'

installClientTelemetry({
  getCsrfToken: getCachedCsrfToken,
  isDisabled: isDemoMode,
})

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
