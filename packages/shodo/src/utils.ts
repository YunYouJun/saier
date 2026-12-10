export interface ShodoStrokePoint {
  X: number
  Y: number
  T: number
  P: number
}

export interface ShodoOperation {
  O: number
  D: ShodoStrokePoint[] | string | number | undefined
}

export interface ShodoHistoryData {
  v: string
  dpi: number
  pv: number
  w: number
  h: number
  sh: ShodoOperation[]
}

export function plain2Object(data: string): ShodoHistoryData {
  const a = data.split('|')
  const header = a.shift() ?? ''
  const [v = '', dpi, pv, w, h] = header.split(',')
  const sh: ShodoOperation[] = []

  a.forEach((d) => {
    const b = d.split(';')
    const O = b.shift() ?? ''
    let D: ShodoOperation['D']

    if (+O === 0) {
      const points: ShodoStrokePoint[] = []
      b.forEach((s) => {
        const [X, Y, T, P] = s.split(',')

        points.push({
          X: +X,
          Y: +Y,
          T: +T,
          P: +P,
        })
      })
      D = points
    }
    else if (+O === 2) {
      D = b.shift()
    }
    else {
      D = +(b.shift() as string)
    }

    sh.push({
      O: +O,
      D,
    })
  })

  return {
    v,
    dpi: +dpi,
    pv: +pv,
    w: +w,
    h: +h,
    sh,
  }
}

export function object2Plain(data: ShodoHistoryData): string {
  const { v, dpi, pv, w, h, sh } = data
  const result = [`${v},${dpi},${pv},${w},${h}`]

  sh.forEach(({ O, D }) => {
    const ds = [`${O}`]

    if (Array.isArray(D)) {
      D.forEach(({ X, Y, T }) => {
        ds.push(`${X.toFixed(2)},${Y.toFixed(2)},${T},${1}`)
      })
    }
    else {
      ds.push(D == null ? '' : String(D))
    }

    result.push(ds.join(';'))
  })

  return result.join('|')
}
