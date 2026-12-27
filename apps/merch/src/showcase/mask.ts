import type { PrintSize } from '@saier/print'

/** Validate in a small buffer, keeping the source resolution for alignment at export. */
export async function readFoilMask(file: File, artwork: PrintSize): Promise<HTMLImageElement> {
  if (file.type !== 'image/png')
    throw new Error('局部烫印需要一张透明背景的 PNG。')
  const url = URL.createObjectURL(file)
  try {
    const image = new Image()
    image.src = url
    await image.decode().catch(() => {
      throw new Error('无法读取烫印图层，请重新选择 PNG。')
    })
    const { naturalWidth: w, naturalHeight: h } = image
    if (Math.abs((w * artwork[1]) / (h * artwork[0]) - 1) > 0.001)
      throw new Error('烫印图层和原图的宽高比不同，请从同一画布导出透明 PNG。')

    const check = document.createElement('canvas')
    check.width = check.height = 256
    const g = check.getContext('2d', { willReadFrequently: true })!
    g.drawImage(image, 0, 0, 256, 256)
    const pixels = g.getImageData(0, 0, 256, 256).data
    let min = 255
    let max = 0
    for (let i = 3; i < pixels.length; i += 4) {
      min = Math.min(min, pixels[i]!)
      max = Math.max(max, pixels[i]!)
    }
    if (max === 0 || min === 255)
      throw new Error('请只保留需要烫印的图案，其余区域设为透明。')
    return image
  }
  finally {
    URL.revokeObjectURL(url)
  }
}
