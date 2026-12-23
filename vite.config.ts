import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
export default defineConfig({
  plugins: [react()],
  base: './',
  server: {
    proxy: {
      '^/(api/|v1/|_dsh/|health$)': {
        ws: true,
        target: 'http://127.0.0.1:17861',
        changeOrigin: true,
        configure(proxy) {
          proxy.on('proxyReqWs', (out, req) => {
            if (req.headers.origin === 'http://127.0.0.1:5173')
              out.setHeader('Origin', 'http://127.0.0.1:17861')
          })
          proxy.on('proxyReq', (out, req) => {
            if (req.headers.origin === 'http://127.0.0.1:5173')
              out.setHeader('Origin', 'http://127.0.0.1:17861')
          })
        },
      },
    },
  },
})
