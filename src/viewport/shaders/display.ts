/** Covers the target with one triangle. */
export const screenVertex = /* glsl */ `
out vec2 vUv;
void main() {
  vUv = position.xy * 0.5 + 0.5;
  gl_Position = vec4(position.xy, 1.0, 1.0);
}
`;

export const averageFragment = /* glsl */ `
precision highp float;
uniform highp sampler2D uImage;
uniform float uShare;
out vec4 outColor;
void main() { outColor = vec4(texelFetch(uImage, ivec2(gl_FragCoord.xy), 0).rgb, uShare); }
`;

/** Undoes the squeeze of `present`, then applies a filmic curve that keeps
 * highlights on skin from turning yellow. */
export const displayFragment = /* glsl */ `
precision highp float;
uniform highp sampler2D uImage;
out vec4 outColor;
void main() {
  vec3 c = texelFetch(uImage, ivec2(gl_FragCoord.xy), 0).rgb;
  c /= 1.0 - min(max(c.r, max(c.g, c.b)), 0.985);
  vec3 x = c * 0.92;
  float peak = max(x.r, max(x.g, x.b));
  vec3 curve = (x * (2.35 * x + 0.10)) / (x * (2.18 * x + 0.62) + 0.13);
  float mapped = (peak * (2.35 * peak + 0.10)) / (peak * (2.18 * peak + 0.62) + 0.13);
  vec3 hue = x * (mapped / max(peak, 1e-4));
  c = clamp(mix(hue, curve, 0.62), 0.0, 1.0);
  c = mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c));
  float grain = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715)))) - 0.5;
  outColor = vec4(c + grain / 255.0, 1.0);
}
`;

export const backdropFragment = /* glsl */ `
precision highp float;
in vec2 vUv;
uniform vec3 uCenter;
uniform vec3 uEdge;
out vec4 outColor;
void main() {
  float d = smoothstep(0.0, 0.95, length((vUv - vec2(0.5, 0.56)) * vec2(1.15, 1.0)));
  outColor = vec4(mix(uCenter, uEdge, d), 1.0);
}
`;

/** Display value of a gray level written by a surface shader. */
export function displayed(squeezed: number): number {
  const x = (squeezed / (1 - Math.min(squeezed, 0.985))) * 0.92;
  const c = Math.min(1, (x * (2.35 * x + 0.1)) / (x * (2.18 * x + 0.62) + 0.13));
  return c < 0.0031308 ? c * 12.92 : 1.055 * c ** (1 / 2.4) - 0.055;
}

/** What to write so that the display shows `value`. */
export function undisplayed(value: number): number {
  let [low, high] = [0, 0.985];
  for (let i = 0; i < 40; i++) {
    const middle = (low + high) / 2;
    if (displayed(middle) < value) low = middle;
    else high = middle;
  }
  return (low + high) / 2;
}
