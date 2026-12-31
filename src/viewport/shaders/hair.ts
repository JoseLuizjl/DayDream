import { lighting } from "./lighting";

export const POINTS_WIDTH = 2048;
export const MAX_CONTROLS = 160;

/** Strands as camera-facing ribbons, at least one pixel wide. */
export const hairVertex = /* glsl */ `
uniform highp sampler2D uPoints;
uniform int uPerStrand;
uniform vec3 uControl[${MAX_CONTROLS}];
uniform int uCarried;
uniform float uPixel;
uniform float uThicken;
in vec4 aControlRoot;
in vec4 aControlTip;
in vec4 aWeightRoot;
in vec4 aWeightTip;
in float aWidth;
out vec3 vWorld;
out vec3 vTangent;
out float vAlpha;
out float vBuried;
out float vSeed;
out float vAlong;

vec3 carry(vec4 control, vec4 weight) {
  return uControl[int(control.x)] * weight.x + uControl[int(control.y)] * weight.y
    + uControl[int(control.z)] * weight.z + uControl[int(control.w)] * weight.w;
}

vec4 pointAt(int i) {
  int k = gl_InstanceID * uPerStrand + clamp(i, 0, uPerStrand - 1);
  return texelFetch(uPoints, ivec2(k % ${POINTS_WIDTH}, k / ${POINTS_WIDTH}), 0);
}

void main() {
  int i = int(position.x);
  vec4 q = pointAt(i);
  vec3 t = normalize(pointAt(i + 1).xyz - pointAt(i - 1).xyz + vec3(1e-7));
  float s = position.x / float(uPerStrand - 1);
  vec3 p = q.xyz;
  if (uCarried == 1) p += mix(carry(aControlRoot, aWeightRoot), carry(aControlTip, aWeightTip), s);

  bool ortho = projectionMatrix[3][3] == 1.0;
  vec3 v = ortho ? vec3(viewMatrix[0][2], viewMatrix[1][2], viewMatrix[2][2]) : normalize(cameraPosition - p);
  float depth = ortho ? 1.0 : -(viewMatrix * vec4(p, 1.0)).z;
  float width = aWidth * uThicken * (1.0 - 0.85 * s * s * s);
  float least = uPixel * depth * 0.62;
  float w = max(width, least);
  vAlpha = clamp(width / w, 0.0, 1.0);
  p += normalize(cross(t, v)) * position.y * w;
  vWorld = p;
  vTangent = t;
  vBuried = q.w;
  vSeed = fract(float(gl_InstanceID) * 0.61803399);
  vAlong = s;
  gl_Position = projectionMatrix * viewMatrix * vec4(p, 1.0);
}
`;

/** Two shifted highlights over a wrapped diffuse term, after Marschner. */
export const hairFragment = /* glsl */ `
precision highp float;
${lighting}
uniform vec3 uColor;
uniform float uGray;
uniform float uOpacity;
uniform float uBrow;
in vec3 vWorld;
in vec3 vTangent;
in float vAlpha;
in float vBuried;
in float vSeed;
in float vAlong;
out vec4 outColor;

float lobe(float x, float width) {
  return exp(-x * x / (2.0 * width * width)) / (width * 2.5066);
}

void main() {
  vec3 t = normalize(vTangent);
  vec3 v = normalize(cameraPosition - vWorld);
  vec3 base = uColor * mix(0.72, 1.32, fract(vSeed * 7.13)) * mix(0.75, 1.12, vAlong);
  if (fract(vSeed * 13.7) < uGray) base = vec3(0.52, 0.51, 0.50) * mix(0.8, 1.1, vSeed);
  float open = 1.0 - 0.86 * vBuried;
  float shade = mix(0.12, 1.0, keyShadow(vWorld, v, 6.0));
  float sinV = dot(t, v);
  float shift = (vSeed - 0.5) * 0.12;
  vec3 c = base * mix(uGround, uSky, 0.62 + 0.3 * t.y) * open * 1.3;
  for (int i = 0; i < uLightCount; i++) {
    vec3 l = uLightDir[i];
    float sinL = dot(t, l);
    float cosL = sqrt(max(1.0 - sinL * sinL, 0.0));
    float soft = 0.35 / sqrt(uLightSharp[i]);
    vec3 outward = normalize(vWorld - vec3(0.0, 0.30, 0.0));
    float facing = mix(1.0, smoothstep(-0.45, 0.65, dot(outward, l)), 1.0 - uBrow);
    vec3 light = uLightColor[i] * (i == 0 ? shade : 1.0) * facing * open;
    float half_ = 0.5 * (sinL + sinV);
    float around = 0.5 + 0.5 * dot(normalize(l - t * sinL + 1e-5), normalize(v - t * sinV + 1e-5));
    c += light * base * cosL * 0.85;
    c += light * (0.030 * lobe(half_ + 0.055 + shift, 0.085 + soft) * cosL * (0.35 + 0.65 * around));
    c += light * base * (0.42 * lobe(half_ - 0.095 + shift, 0.15 + soft) * cosL * around);
    // Light passing through strands seen against it.
    c += light * sqrt(base) * 0.10 * pow(1.0 - around, 3.0) * lobe(half_ - 0.05, 0.14 + soft) * (1.0 - uBrow);
  }
  float dither = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715)) + vSeed));
  float alpha = vAlpha * uOpacity * smoothstep(1.0, 0.82, vAlong * uBrow);
  outColor = vec4(present(c), clamp(alpha + (dither - 0.5) * 0.24, 0.0, 1.0));
}
`;

export const hairDepthFragment = /* glsl */ `
precision highp float;
in float vAlpha;
in float vSeed;
out vec4 outColor;
void main() {
  if (vAlpha < 0.25 + 0.5 * vSeed) discard;
  outColor = vec4(1.0);
}
`;
