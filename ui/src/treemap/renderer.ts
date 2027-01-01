import { rgb } from './colors'
import type { Quad } from './paint'

const VERTEX = `#version 300 es
layout(location = 0) in vec4 a_rect;
layout(location = 1) in vec4 a_fill;
layout(location = 2) in vec4 a_outline;
layout(location = 3) in vec4 a_inner;
uniform vec2 u_view;
out vec2 v_local;
flat out vec2 v_size;
flat out vec4 v_fill;
flat out vec4 v_outline;
flat out vec4 v_inner;
void main() {
  vec2 corner = vec2(gl_VertexID & 1, gl_VertexID >> 1);
  vec2 pos = a_rect.xy + corner * a_rect.zw;
  v_local = corner * a_rect.zw;
  v_size = a_rect.zw;
  v_fill = a_fill;
  v_outline = a_outline;
  v_inner = a_inner;
  gl_Position = vec4(pos.x / u_view.x * 2.0 - 1.0, 1.0 - pos.y / u_view.y * 2.0, 0.0, 1.0);
}`

// Distances are in CSS pixels; u_dpr turns them into device pixels for one-pixel antialiasing.
const FRAGMENT = `#version 300 es
precision highp float;
uniform float u_dpr;
in vec2 v_local;
flat in vec2 v_size;
flat in vec4 v_fill;
flat in vec4 v_outline;
flat in vec4 v_inner;
out vec4 color;
void main() {
  vec2 half_size = v_size * 0.5;
  float radius = min(v_inner.a, min(half_size.x, half_size.y));
  vec2 q = abs(v_local - half_size) - (half_size - radius);
  float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
  // Square tiles touch their neighbors; softening their edges would draw seams between them.
  float coverage = radius > 0.0 ? clamp(0.5 - d * u_dpr, 0.0, 1.0) : 1.0;
  float light = radius > 0.0 ? 0.18 * (1.0 - smoothstep(0.5, 2.0, v_local.y)) : 0.0;
  vec3 rgb = mix(v_fill.rgb, vec3(1.0), light);
  float width = v_outline.a;
  if (width > 0.0) {
    rgb = mix(rgb, v_inner.rgb, clamp(0.5 + (d + width + 1.0) * u_dpr, 0.0, 1.0));
    rgb = mix(rgb, v_outline.rgb, clamp(0.5 + (d + width) * u_dpr, 0.0, 1.0));
  }
  float alpha = v_fill.a * coverage;
  color = vec4(rgb * alpha, alpha);
}`

const FLOATS = 16

export interface Renderer {
  /** width and height are in CSS pixels; the canvas backing store must already be scaled by dpr. */
  draw(quads: readonly Quad[], width: number, height: number, dpr: number): void
  dispose(): void
}

function build(gl: WebGL2RenderingContext) {
  const program = gl.createProgram()
  const vertex = gl.createShader(gl.VERTEX_SHADER)
  const fragment = gl.createShader(gl.FRAGMENT_SHADER)
  const vao = gl.createVertexArray()
  const buffer = gl.createBuffer()
  if (!program || !vertex || !fragment || !vao || !buffer) return null
  for (const [shader, source] of [[vertex, VERTEX], [fragment, FRAGMENT]] as const) {
    gl.shaderSource(shader, source)
    gl.compileShader(shader)
    gl.attachShader(program, shader)
  }
  gl.linkProgram(program)
  const linked = gl.getProgramParameter(program, gl.LINK_STATUS) as boolean
  if (!linked) console.warn('Disk map shader failed', gl.getProgramInfoLog(program), gl.getShaderInfoLog(vertex), gl.getShaderInfoLog(fragment))
  gl.deleteShader(vertex)
  gl.deleteShader(fragment)
  if (!linked) return null
  gl.bindVertexArray(vao)
  gl.bindBuffer(gl.ARRAY_BUFFER, buffer)
  for (let i = 0; i < 4; i++) {
    gl.enableVertexAttribArray(i)
    gl.vertexAttribPointer(i, 4, gl.FLOAT, false, FLOATS * 4, i * 16)
    gl.vertexAttribDivisor(i, 1)
  }
  return { program, vao, buffer, view: gl.getUniformLocation(program, 'u_view'), dpr: gl.getUniformLocation(program, 'u_dpr') }
}

/** Null when this PC cannot draw with WebGL2. onRestored runs after a lost context comes back. */
export function createRenderer(canvas: HTMLCanvasElement, onRestored: () => void): Renderer | null {
  const gl = canvas.getContext('webgl2', { antialias: false, depth: false, stencil: false })
  if (!gl) return null
  let state = build(gl)
  if (!state && !gl.isContextLost()) return null
  const lost = (e: Event) => {
    e.preventDefault()
    state = null
  }
  const restored = () => {
    state = build(gl)
    onRestored()
  }
  canvas.addEventListener('webglcontextlost', lost)
  canvas.addEventListener('webglcontextrestored', restored)
  return {
    draw(quads, width, height, dpr) {
      if (!state) return
      const data = new Float32Array(quads.length * FLOATS)
      quads.forEach((q, i) => {
        data.set([q.x, q.y, q.w, q.h, ...q.fill, q.alpha, ...q.outlineColor, q.outline, ...rgb(q.label), q.radius], i * FLOATS)
      })
      gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight)
      gl.clearColor(0, 0, 0, 0)
      gl.clear(gl.COLOR_BUFFER_BIT)
      gl.enable(gl.BLEND)
      gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA)
      gl.useProgram(state.program)
      gl.uniform2f(state.view, width, height)
      gl.uniform1f(state.dpr, dpr)
      gl.bindVertexArray(state.vao)
      gl.bindBuffer(gl.ARRAY_BUFFER, state.buffer)
      gl.bufferData(gl.ARRAY_BUFFER, data, gl.DYNAMIC_DRAW)
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, quads.length)
    },
    dispose() {
      canvas.removeEventListener('webglcontextlost', lost)
      canvas.removeEventListener('webglcontextrestored', restored)
      if (!state) return
      gl.deleteBuffer(state.buffer)
      gl.deleteVertexArray(state.vao)
      gl.deleteProgram(state.program)
      state = null
    },
  }
}
