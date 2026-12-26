import { invoke, isTauri } from '@tauri-apps/api/core'

export async function saveReport(blob: Blob, extension: 'png' | 'md' | 'json', label: string) {
  if (isTauri()) {
    const name = await invoke<string>('save_benchmark', {
      extension,
      data: Array.from(new Uint8Array(await blob.arrayBuffer())),
    })
    return '已保存到下载目录 · ' + name
  }
  const a = document.createElement('a')
  a.download = 'fastllm-' + label + '.' + extension
  a.href = URL.createObjectURL(blob)
  a.click()
  setTimeout(() => URL.revokeObjectURL(a.href), 5000)
  return '已生成 ' + a.download
}
