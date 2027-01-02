// Builds src/shared/world-map.json for the Statistics page from world-atlas 2.0.2 (countries-110m.json,
// TopoJSON; see docs/THIRD-PARTY-NOTICES.md). Usage: node scripts/build-world-map.mjs <countries-110m.json>
// Equal Earth projection, whole units, without Antarctica. Countries are keyed by their ISO 3166-1 number
// without leading zeros; land without a number goes into `land`, shown without a count.
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const source = process.argv[2]
if (!source) { console.error('Usage: node scripts/build-world-map.mjs <countries-110m.json>'); process.exit(1) }
const topo = JSON.parse(readFileSync(source, 'utf8'))
const WIDTH = 1000
const ANTARCTICA = '010'

const [sx, sy] = topo.transform.scale, [tx, ty] = topo.transform.translate
const arcs = topo.arcs.map(arc => { let x = 0, y = 0; return arc.map(([dx, dy]) => [(x += dx) * sx + tx, (y += dy) * sy + ty]) })

const A1 = 1.340264, A2 = -0.081106, A3 = 0.000893, A4 = 0.003796, M = Math.sqrt(3) / 2
function equalEarth([lon, lat]) {
  const l = lon * Math.PI / 180, t = Math.asin(M * Math.sin(lat * Math.PI / 180)), t2 = t * t, t6 = t2 * t2 * t2
  return [l * Math.cos(t) / (M * (A1 + 3 * A2 * t2 + t6 * (7 * A3 + 9 * A4 * t2))), t * (A1 + A2 * t2 + t6 * (A3 + A4 * t2))]
}

// Cuts a ring at longitude `edge`, keeping the side where `side * lon <= side * edge` (Sutherland-Hodgman).
function cut(points, edge, side) {
  const inside = p => side * p[0] <= side * edge
  return points.flatMap((p, i) => {
    const q = points[(i + 1) % points.length]
    const kept = inside(p) ? [p] : []
    if (inside(p) !== inside(q)) kept.push([edge, p[1] + (q[1] - p[1]) * (edge - p[0]) / (q[0] - p[0])])
    return kept
  })
}

// Land that crosses the 180th meridian (Russia, Fiji) jumps from one side of the map to the other. Its
// longitudes are made continuous first, then each copy of the world keeps its own part.
function split(points) {
  let turn = 0
  const line = points.map(([lon, lat], i) => {
    const step = i ? lon - points[i - 1][0] : 0
    if (step > 180) turn -= 360
    else if (step < -180) turn += 360
    return [lon + turn, lat]
  })
  return [-360, 0, 360].map(shift => cut(cut(line.map(([lon, lat]) => [lon + shift, lat]), 180, 1), -180, -1)).filter(part => part.length > 2)
}

function rings(indexes) {
  const points = []
  for (const i of indexes) {
    const arc = i < 0 ? [...arcs[~i]].reverse() : arcs[i]
    points.push(...(points.length ? arc.slice(1) : arc))
  }
  return split(points).map(part => part.map(equalEarth))
}

const geometries = topo.objects.countries.geometries.filter(g => g.id !== ANTARCTICA && g.arcs)
const polygonsOf = g => g.type === 'Polygon' ? [g.arcs] : g.arcs
const shapes = geometries.map(g => ({ id: g.id, rings: polygonsOf(g).flatMap(polygon => polygon.flatMap(rings)) }))

let minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity
for (const { rings } of shapes) for (const r of rings) for (const [x, y] of r) { minX = Math.min(minX, x); maxX = Math.max(maxX, x); minY = Math.min(minY, y); maxY = Math.max(maxY, y) }
const scale = WIDTH / (maxX - minX)
const height = Math.ceil((maxY - minY) * scale)

function path(rings) {
  let out = ''
  for (const r of rings) {
    const pts = []
    for (const [x, y] of r) {
      const p = [Math.round((x - minX) * scale), Math.round((maxY - y) * scale)]
      const last = pts[pts.length - 1]
      if (!last || last[0] !== p[0] || last[1] !== p[1]) pts.push(p)
    }
    if (pts.length > 1 && pts[0][0] === pts[pts.length - 1][0] && pts[0][1] === pts[pts.length - 1][1]) pts.pop()
    if (pts.length < 3) continue
    out += 'M' + pts[0].join(' ') + 'l' + pts.slice(1).map((p, i) => (p[0] - pts[i][0]) + ' ' + (p[1] - pts[i][1])).join(' ').replace(/ -/g, '-') + 'z'
  }
  return out
}

const countries = {}
let land = ''
for (const shape of shapes) {
  const d = path(shape.rings)
  if (!d) continue
  if (shape.id && /^\d{3}$/.test(shape.id)) countries[String(Number(shape.id))] = (countries[String(Number(shape.id))] ?? '') + d
  else land += d
}
const out = JSON.stringify({ width: WIDTH, height, countries, land })
const target = fileURLToPath(new URL('../src/shared/world-map.json', import.meta.url))
writeFileSync(target, out + '\n')
console.log(`${Object.keys(countries).length} countries, ${out.length} bytes -> ${target}`)
