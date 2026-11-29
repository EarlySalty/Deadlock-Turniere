import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { QueryCache, MutationCache, QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { BrowserRouter } from 'react-router-dom'
import App from './App'
import { ApiError, AuthRequiredError } from '@/api/client'
import './index.css'

function handleAuthError(error: Error) {
  if (!(error instanceof AuthRequiredError)) return
  if (queryClient.getQueryData(['auth', 'me'])) {
    queryClient.setQueryData(['auth', 'expired'], true)
  }
  void queryClient.cancelQueries({ queryKey: ['auth', 'me'] }, { revert: false })
  queryClient.setQueryData(['auth', 'me'], null)
}

const queryClient = new QueryClient({
  queryCache: new QueryCache({ onError: handleAuthError }),
  mutationCache: new MutationCache({ onError: handleAuthError }),
  defaultOptions: {
    queries: {
      staleTime: 30_000,
      retry: (count, error) => !(error instanceof ApiError && error.status === 401) && count < 1,
    },
  },
})

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <BrowserRouter basename="/turnier">
        <App />
      </BrowserRouter>
    </QueryClientProvider>
  </StrictMode>,
)
