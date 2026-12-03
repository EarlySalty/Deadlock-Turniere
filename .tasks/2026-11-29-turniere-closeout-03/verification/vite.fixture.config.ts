import { mergeConfig } from 'vite'
import base from '../../../frontend/vite.config'

export default mergeConfig(base, {
  server: {
    port: 5180,
    proxy: {
      '/turnier/api': { target: 'http://127.0.0.1:8955', changeOrigin: true },
      '/turnier/auth': { target: 'http://127.0.0.1:8955', changeOrigin: true },
    },
  },
})
