import { useEffect, useRef, useState } from 'react'

const mesh = new URL('./fabric.mesh', import.meta.url).href
const vertex = `#version 300 es
layout(location=0) in vec3 position;
layout(location=1) in vec3 normal;
layout(location=2) in vec3 part;
uniform vec4 viewport;
uniform vec3 rotation;
uniform float load;
out vec3 n;
out vec3 surface;
out vec3 emit;
out vec3 model;
const vec3 color[13] = vec3[](
 vec3(.075,.08,.1),vec3(.145,.16,.2),vec3(.19,.205,.24),vec3(.22,.24,.29),
 vec3(.45,.50,.59),vec3(.68,.74,.83),vec3(.84,.88,.94),vec3(.055,.25,.24),
 vec3(.92,.59,.18),vec3(.83,.91,.98),vec3(.23,.32,.4),vec3(.93,.22,.04),vec3(1.,.37,.04));
mat2 turn(float a){return mat2(cos(a),sin(a),-sin(a),cos(a));}
void main(){
 vec3 p=position/4096.;
 vec3 N=normal;
 if(part.y>0.){
   vec2 axis=vec2((part.y-2.)*2.919,.03);
   mat2 r=turn(rotation.z);
   p.xy=r*(p.xy-axis)+axis;
   N.xy=r*N.xy;
 }
 model=p;
 mat2 roll=turn(rotation.x);
 mat2 tilt=turn(-rotation.y);
 p.xy=roll*p.xy; N.xy=roll*N.xy;
 p.yz=tilt*p.yz; N.yz=tilt*N.yz;
 n=N;
 surface=color[int(part.x)];
 emit=vec3(0.);
 if(part.z==1.)emit=vec3(1.,.25,.035)*(.82+load*.96);
 if(part.z==2.)emit=vec3(.035,.8,1.)*(.8+load);
 if(part.z==3.)emit=vec3(.19,1.,.75)*(.53+load);
 gl_Position=vec4(viewport.xy+viewport.zw*p.xy,-p.z*.12,1.);
}`
const fragment = `#version 300 es
precision highp float;
in vec3 n;
in vec3 surface;
in vec3 emit;
in vec3 model;
out vec4 outColor;
void main(){
 vec3 N=normalize(n);
 if(!gl_FrontFacing) N=-N;
 vec3 r=reflect(vec3(0.,0.,-1.),N);
 float key=dot(normalize(vec3(-.55,.75,.92)),N);
 float rim=pow(1.-abs(N.z),3.);
 float band=sin(2.*r.x+r.y+model.x*.53+model.y*.35);
 float softbox=smoothstep(.68,.98,band);
 float edge=pow(max(dot(r,normalize(vec3(.3,.82,.55))),0.),22.);
 vec3 cold=vec3(.26,.68,1.);
 vec3 warm=vec3(1.,.28,.04);
 vec3 reflected=mix(cold,warm,smoothstep(-.6,.7,r.x));
 vec3 c=surface*(.49+max(key,0.)*.59+softbox*.37);
 c+=surface*(edge*.56+reflected*max(.0,-r.z)*1.25);
 c+=reflected*rim*.25 + vec3(.7,.86,1.)*edge*.11;
 outColor=vec4(min(c,vec3(.94))+emit,1.);
}`

type Device = { id: string; usage?: number | null; fan?: number | null }
type Pose = { x: number; y: number }
export const home: Pose = { x: 0, y: 0 }
type Scene = { devices: Device[]; pose: Pose; paused: boolean }

// One context for the entire node. CPU, DIMMs and GPU fan rotors all
// share a single packed vertex buffer, independent of device count.
function renderer(gl: WebGL2RenderingContext, bytes: ArrayBuffer) {
  const [magic, count, cpuEnd, split, end] = new Uint32Array(bytes, 0, 5)
  if (magic !== 0x324d4c46 || bytes.byteLength !== 20 + count * 12 + end * 2 || cpuEnd > split || split > end) {
    throw Error('Invalid fabric mesh')
  }
  const program = gl.createProgram()!
  const buffers: WebGLBuffer[] = []
  const release = () => {
    gl.useProgram(null)
    gl.deleteProgram(program)
    buffers.forEach(b => gl.deleteBuffer(b))
  }
  try {
    for (const [type, src] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]] as const) {
      const shader = gl.createShader(type)!
      gl.shaderSource(shader, src)
      gl.compileShader(shader)
      gl.attachShader(program, shader)
      gl.deleteShader(shader)
    }
    gl.linkProgram(program)
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(program) || 'GL link')
    gl.useProgram(program)
    const bind = (type: number, view: ArrayBufferView) => {
      const buffer = gl.createBuffer()!
      buffers.push(buffer)
      gl.bindBuffer(type, buffer)
      gl.bufferData(type, view, gl.STATIC_DRAW)
    }
    bind(gl.ARRAY_BUFFER, new Uint8Array(bytes, 20, count * 12))
    bind(gl.ELEMENT_ARRAY_BUFFER, new Uint16Array(bytes, 20 + count * 12))
    ;[gl.SHORT, gl.BYTE, gl.UNSIGNED_BYTE].forEach((type, i) => {
      gl.enableVertexAttribArray(i)
      gl.vertexAttribPointer(i, 3, type, i === 1, 12, [0, 6, 9][i])
    })
    gl.enable(gl.DEPTH_TEST)
    const target = gl.getUniformLocation(program, 'viewport')
    const rotation = gl.getUniformLocation(program, 'rotation')
    const load = gl.getUniformLocation(program, 'load')
    const draw = (scene: Scene, boxes: DOMRect[], rect: DOMRect, angles: Map<string, number>) => {
      gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight)
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT)
      const { pose, devices } = scene
      devices.forEach((device, i) => {
        const box = boxes[i]
        if (!box) return
        const gpu = i >= 2, ram = i === 1
        const yaw = (gpu ? .28 : ram ? .24 : -.54) + pose.x
        const pitch = (gpu ? .67 : ram ? .60 : .72) + pose.y
        const x = Math.abs(Math.cos(yaw)), y = Math.abs(Math.sin(yaw))
        const width = gpu ? 9.6 : ram ? 7.95 : 4.35
        const depth = gpu ? 3.8 : ram ? 4.5 : 4.3
        const thickness = gpu ? 1.75 : ram ? .86 : 1.08
        const height = (depth*x + width*y) * Math.abs(Math.cos(pitch)) + thickness * Math.abs(Math.sin(pitch))
        const scale = Math.min(box.width / (width*x + depth*y), box.height / height)
        gl.uniform4f(target, (2 * (box.left - rect.left) + box.width) / rect.width - 1,
          1 - (2 * (box.top - rect.top) + box.height) / rect.height, 2 * scale / rect.width, 2 * scale / rect.height)
        gl.uniform3f(rotation, yaw, pitch, angles.get(device.id) ?? 0)
        gl.uniform1f(load, (device.usage ?? 0) / 100)
        const offset = gpu ? split : ram ? cpuEnd : 0
        gl.drawElements(gl.TRIANGLES, (gpu ? end : ram ? split : cpuEnd) - offset, gl.UNSIGNED_SHORT, offset * 2)
      })
    }
    return { draw, release }
  } catch (error) {
    release()
    throw error
  }
}

export function Surface({ devices, pose, paused }: Scene) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const scene = useRef({ devices, pose, paused })
  const invalidate = useRef<(layout: boolean) => void>(() => {})
  const [ready, setReady] = useState(false)
  const key = devices.map(d => d.id).join(',')
  useEffect(() => {
    const before = scene.current
    const layout = before.devices.length !== devices.length
    scene.current = { devices, pose, paused }
    if (layout || pose !== before.pose || paused !== before.paused || devices.some((d, i) => {
      const old = before.devices[i]
      return d.id !== old.id || d.usage !== old.usage || d.fan !== old.fan
    })) invalidate.current(layout)
  }, [devices, pose, paused])
  useEffect(() => {
    const el = canvas.current!
    const parent = el.parentElement!
    const cancel = new AbortController()
    const reduced = matchMedia('(prefers-reduced-motion: reduce)')
    let render: ReturnType<typeof renderer> | undefined
    let boxes: DOMRect[] = []
    let rect: DOMRect
    const angles = new Map<string, number>()
    let frame = 0, previous = 0, visible = false, dirty = true, first = true
    function request() {
      if (!frame && render && visible && !document.hidden) frame = requestAnimationFrame(paint)
    }
    function paint(now: number) {
      frame = 0
      if (!render || !visible || document.hidden) return
      const current = scene.current
      const spinning = !reduced.matches && !current.paused && current.devices.some(d => d.fan && d.fan > 0)
      if (dirty || (spinning && now - previous >= 40)) {
        if (spinning) {
          const dt = Math.min(now - previous, 80) * .001
          for (const d of current.devices) {
            if (d.fan) angles.set(d.id, ((angles.get(d.id) ?? 0) - dt * d.fan * .09) % (2 * Math.PI))
          }
        }
        render.draw(current, boxes, rect, angles)
        previous = now
        dirty = false
        if (first) { setReady(true); first = false }
      }
      if (spinning) request()
    }
    const update = () => {
      parent.toggleAttribute('data-hidden', document.hidden || !visible)
      dirty = true
      request()
    }
    function resize() {
      rect = el.getBoundingClientRect()
      boxes = Array.from(parent.querySelectorAll('.net-model'), e => e.getBoundingClientRect())
      const dpr = Math.min(1.6, devicePixelRatio)
      const w = Math.max(1, Math.round(rect.width * dpr)), h = Math.max(1, Math.round(rect.height * dpr))
      if (el.width !== w || el.height !== h) {
        el.width = w
        el.height = h
      }
      update()
    }
    const sizes = new ResizeObserver(resize)
    sizes.observe(parent)
    const view = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting
      update()
    })
    view.observe(parent)
    const lost = (e: Event) => {
      e.preventDefault()
      render = undefined
      first = true
      setReady(false)
    }
    let data: ArrayBuffer | undefined
    function init() {
      if (!data || cancel.signal.aborted) return
      try {
        const gl = el.getContext('webgl2', { antialias: true, alpha: true, powerPreference: 'low-power' })
        if (!gl) return
        render = renderer(gl, data)
        resize()
      } catch { setReady(false) }
    }
    invalidate.current = layout => layout ? resize() : update()
    document.addEventListener('visibilitychange', update)
    reduced.addEventListener('change', update)
    el.addEventListener('webglcontextlost', lost)
    el.addEventListener('webglcontextrestored', init)
    fetch(mesh, { signal: cancel.signal }).then(async res => {
      if (!res.ok) return res.body?.cancel()
      data = await res.arrayBuffer()
      init()
    }).catch(() => {})
    return () => {
      cancel.abort()
      invalidate.current = () => {}
      sizes.disconnect()
      view.disconnect()
      document.removeEventListener('visibilitychange', update)
      reduced.removeEventListener('change', update)
      el.removeEventListener('webglcontextlost', lost)
      el.removeEventListener('webglcontextrestored', init)
      cancelAnimationFrame(frame)
      render?.release()
    }
  }, [])
  return <canvas ref={canvas} className={'net-surface' + (ready ? ' ready' : '')} data-ids={key} aria-hidden="true" />
}
