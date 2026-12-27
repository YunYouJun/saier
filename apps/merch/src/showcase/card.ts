import type { Context } from './drawing'
import type { Frame } from './product'
import type { Poster } from './settings'
import { fill, line, linear, oval, rad, rectangle, shadow, star } from './drawing'

const colors = {
  sakura: { desk: ['#fff5e8', '#ffeff7', '#d9cfee'], checks: '#ad71a4', ink: '#655699', accent: '#d95582', tape: '#8cd5e7b8' },
  sky: { desk: ['#f6feff', '#e1f4ff', '#acbce7'], checks: '#718cbb', ink: '#354e98', accent: '#3b98c7', tape: '#f6bcdbb8' },
  oat: { desk: ['#fffce5', '#fde9d5', '#f4cda9'], checks: '#c68a64', ink: '#825343', accent: '#b54b37', tape: '#8fcfbdc2' },
}
const stripes = ['#fce5f1', '#ffedce', '#d2f3ff', '#d8d8ff', '#f4e9ff']

/** Gingham table, candy-striped backing card and captions in a 1200-unit composition. */
export function drawCard(g: Context, h: number, poster: Poster): Frame {
  const theme = colors[poster.palette]
  const height = h * 0.82
  const width = 944
  const left = -width / 2
  const top = -height / 2
  const tape = rectangle(220, top + 4, 300, 84)
  g.fillStyle = linear(g, 1100, 0, 110, h, theme.desk)
  g.fillRect(0, 0, 1200, h)
  g.save()
  g.rotate(rad(5))
  g.globalAlpha = 0.14
  g.fillStyle = theme.checks
  for (let i = -200; i < 2000; i += 92) {
    g.fillRect(i, -200, 46, 2200)
    g.fillRect(-200, i, 2200, 46)
  }
  g.restore()

  g.save()
  g.translate(600, h / 2 + 12)
  g.rotate(rad(-6))
  const backing = rectangle(left, top, width, height, 44)
  shadow(g, backing, '#48346355', 60, 4, 37, theme.ink)
  shadow(g, backing, '#47316b55', 8, 4, 9, '#fff')
  g.save()
  g.clip(backing)
  g.transform(1, 0, -0.9, 1, 0, 0)
  for (let i = 0; i < 50; i++) {
    g.fillStyle = stripes[i % stripes.length]!
    g.fillRect(i * 54 - 1350, top, 55, height)
  }
  g.restore()
  line(g, backing, 2, '#fffc')
  const paper = rectangle(left + 25, top + 25, width - 50, height - 50, 28)
  fill(g, paper, linear(g, 0, top, 0, -top, ['#fffffe', '#fffdfc', '#fffbfc']))
  line(g, paper, 1.5, `${theme.checks}80`)
  const slot = rectangle(-78, top + 86, 156, 31, 16)
  fill(g, slot, linear(g, 0, top + 86, 0, top + 117, [theme.checks, theme.desk[2]!, theme.desk[1]!]))
  line(g, slot, 1, '#67426c24')
  if (poster.demo) {
    g.font = 'italic 700 42px Georgia, serif'
    g.fillStyle = linear(g, -415, 0, -171, 0, [[0, theme.ink], [0.38, theme.ink], [0.39, theme.accent], [0.69, theme.accent], [0.7, theme.ink]])
    g.fillText('YunYouJun', left + 74, top + 119)
  }
  else {
    for (let i = 0; i < 3; i++)
      fill(g, star(left + 88 + 39 * i, top + 101, i === 1 ? 20 : 10), i === 1 ? theme.accent : theme.ink)
  }
  fill(g, star(-376, height * 0.126, 28), `${theme.checks}80`)
  fill(g, star(355, -height * 0.17, 34), `${theme.accent}80`)
  fill(g, star(398, -height * 0.21, 14), `${theme.ink}66`)

  // Keep even long, mixed-script custom titles safely inside the printed area.
  const bottom = height / 2 - 109
  g.textBaseline = 'middle'
  g.font = 'bold 60px "PingFang SC", "Microsoft YaHei", sans-serif'
  const title = poster.title.trim()
  const credit = poster.author.trim()
  const titleWidth = g.measureText(title).width
  const stacked = !!title && !!credit && (titleWidth > 660 || Array.from(credit).length > 17)
  g.fillStyle = linear(g, left + 70, 0, left + 370, 0, [[0, theme.ink], [0.415, theme.ink], [0.416, theme.accent], [0.57, theme.accent], [0.58, theme.ink]])
  g.fillText(title, left + 70, stacked ? bottom - 26 : bottom, stacked ? 610 : credit ? 445 : 795)
  g.fillStyle = theme.ink
  g.textAlign = stacked ? 'left' : 'right'
  g.font = '500 24px "PingFang SC", "Microsoft YaHei", sans-serif'
  g.fillText(credit, stacked ? left + 70 : 406, stacked ? bottom + 32 : bottom + 20, stacked || !title ? 795 : 312)
  const starCount = !credit && titleWidth > 625 ? 0 : 3
  for (let i = 0; i < starCount; i++) {
    const spark = star(264 + i * 58, credit ? bottom - 28 : bottom, 14)
    if (i === 1)
      line(g, spark, 2, theme.accent)
    else
      fill(g, spark, `${theme.accent}a3`)
  }

  g.translate(370, top + 46)
  g.rotate(rad(34))
  g.translate(-370, -top - 46)
  fill(g, tape, theme.tape)
  for (let i = 0; i < 15; i++) {
    for (let j = 0; j < 4; j++)
      fill(g, oval(230 + i * 20, top + 14 + j * 21, 3.45), '#ffffff9e')
  }
  g.restore()

  return { x: 594, y: h / 2 - (stacked ? 32 : 17), width: 755, height: height - (stacked ? 393 : 352), rotation: 3 }
}
