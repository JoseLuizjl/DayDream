import { lighting } from "./lighting";

export const eyeVertex = /* glsl */ `
uniform vec4 uEye;
uniform mat3 uGaze;
out vec3 vWorld;
out vec3 vNormal;
out vec3 vLocal;
void main() {
  vec3 local = position - uEye.xyz;
  vLocal = local / uEye.w;
  vWorld = uEye.xyz + uGaze * local;
  vNormal = uGaze * normal;
  gl_Position = projectionMatrix * viewMatrix * vec4(vWorld, 1.0);
}
`;

/** Shadow the lids cast on the eyeball, from the current lid aperture. */
const occlusion = /* glsl */ `
uniform vec3 uLidInner;
uniform vec3 uLidOuter;
uniform float uLidUpper;
uniform float uLidLower;
float lidOcclusion(vec3 world) {
  float u = clamp((world.x - uLidInner.x) / (uLidOuter.x - uLidInner.x), 0.0, 1.0);
  float base = mix(uLidInner.y, uLidOuter.y, u);
  float arch = pow(4.0 * u * (1.0 - u), 0.62);
  float top = base + (uLidUpper - 0.5 * (uLidInner.y + uLidOuter.y)) * arch - world.y;
  float bottom = world.y - base + (0.5 * (uLidInner.y + uLidOuter.y) - uLidLower) * arch;
  float corner = smoothstep(0.0, 0.12, u) * smoothstep(1.0, 0.90, u);
  return mix(0.30, 1.0, smoothstep(-0.0010, 0.0048, top) * smoothstep(-0.0012, 0.0022, bottom)) * mix(0.62, 1.0, corner);
}
`;

export const eyeFragment = /* glsl */ `
precision highp float;
${lighting}
${occlusion}
uniform sampler2D uIris;
uniform vec3 uIrisOuter;
uniform vec3 uIrisInner;
uniform float uPupil;
uniform float uRedness;
uniform int uClay;
uniform vec3 uClayColor;
in vec3 vWorld;
in vec3 vNormal;
in vec3 vLocal;
out vec4 outColor;
const float LIMBUS = 0.405;

void main() {
  vec3 n = normalize(vNormal);
  vec3 v = normalize(cameraPosition - vWorld);
  float r = length(vLocal.xy) / LIMBUS;
  if (vLocal.z < 0.0) r = 9.0;
  float shade = keyShadow(vWorld, n, 4.0);
  float lid = lidOcclusion(vWorld);

  if (uClay == 1) {
    vec3 c = skyColor(n) * 0.9;
    for (int i = 0; i < uLightCount; i++) c += uLightColor[i] * lobeIrradiance(dot(n, uLightDir[i]), uLightSharp[i]) * (i == 0 ? shade : 1.0);
    float ring = 1.0 - 0.45 * smoothstep(1.0, 0.94, r) * (1.0 - 0.5 * smoothstep(uPupil + 0.03, uPupil - 0.03, r) * -1.0);
    outColor = vec4(present(c * uClayColor * ring * lid), 1.0);
    return;
  }

  float angle = atan(-vLocal.y, vLocal.x) / 6.2831853 + 0.5;
  // Derivatives of the angle jump at the seam; take them from a second branch.
  vec2 gx = dFdx(vec2(fract(angle + 0.5), r)), gy = dFdy(vec2(fract(angle + 0.5), r));
  vec2 hx = dFdx(vec2(angle, r)), hy = dFdy(vec2(angle, r));
  bool first = abs(hx.x) + abs(hy.x) < abs(gx.x) + abs(gy.x);
  vec2 dx = first ? hx : gx, dy = first ? hy : gy;
  float radial = clamp((r - uPupil) / (1.0 - uPupil), 0.0, 1.0);
  vec3 iris = textureGrad(uIris, vec2(angle, radial * 0.98 + 0.01), dx, dy).rgb;
  float vessel = r > 1.0 ? textureGrad(uIris, vec2(angle, clamp((r - 1.0) / 1.4, 0.01, 0.99)), dx, dy).b : 0.0;

  float red = 0.08 + uRedness * (0.20 * smoothstep(1.0, 2.2, r) + 0.75 * vessel);
  vec3 sclera = vec3(0.74, 0.715, 0.69) * vec3(1.0, 1.0 - red * 0.55, 1.0 - red * 0.60);
  vec3 stroma = mix(uIrisInner, uIrisOuter, smoothstep(0.05, 0.62, radial + 0.25 * (iris.g - 0.5)));
  stroma *= 0.35 + 1.45 * iris.r;
  stroma *= 1.0 - 0.75 * smoothstep(0.78, 1.0, r);
  stroma *= smoothstep(uPupil - 0.03, uPupil + 0.03, r);
  float white = smoothstep(0.93, 1.09, r);
  vec3 albedo = mix(stroma, sclera, white);

  vec3 light = skyColor(n) * 0.95;
  for (int i = 0; i < uLightCount; i++) {
    vec3 l = uLightDir[i];
    // The cornea focuses light onto the far side of the iris.
    float caustic = 1.0 + 1.3 * (1.0 - white) * smoothstep(0.2, 0.9, radial) * clamp(0.5 - 1.6 * dot(vLocal.xy, l.xy), 0.0, 1.0);
    float sharp = 1.0 / (1.0 / uLightSharp[i] + 0.35 * white);
    light += uLightColor[i] * lobeIrradiance(dot(mix(vec3(0.0, 0.0, 1.0), n, max(white, 0.55)), l), sharp) * caustic * (i == 0 ? shade : 1.0);
  }
  outColor = vec4(present(albedo * light * lid), 1.0);
}
`;

/** Tear film over the whole eye: reflections only. */
export const corneaFragment = /* glsl */ `
precision highp float;
${lighting}
${occlusion}
in vec3 vWorld;
in vec3 vNormal;
in vec3 vLocal;
out vec4 outColor;

float window(vec3 d, vec3 l, float lambda) {
  vec3 side = normalize(cross(vec3(0.0, 1.0, 0.0), l));
  vec3 up = cross(l, side);
  float size = 0.62 / sqrt(lambda);
  vec2 q = abs(vec2(dot(d, side), dot(d, up))) - vec2(size, size * 1.35);
  float edge = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0);
  return dot(d, l) > 0.0 ? smoothstep(0.035, -0.01, edge) : 0.0;
}

void main() {
  vec3 n = normalize(vNormal);
  vec3 v = normalize(cameraPosition - vWorld);
  vec3 d = reflect(-v, n);
  float f = 0.025 + 0.975 * pow(1.0 - clamp(dot(n, v), 0.0, 1.0), 5.0);
  float lid = lidOcclusion(vWorld);
  vec3 c = skyColor(d) * 0.55 * smoothstep(0.35, 1.0, lid);
  for (int i = 0; i < uLightCount; i++) c += uLightColor[i] * uLightSharp[i] * 1.1 * window(d, uLightDir[i], uLightSharp[i]);
  outColor = vec4(present(c * f) * smoothstep(0.32, 0.75, lid), 0.0);
}
`;
