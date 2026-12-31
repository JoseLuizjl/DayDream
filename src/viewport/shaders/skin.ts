import { deform } from "./deform";
import { lighting } from "./lighting";

export const skinVertex = /* glsl */ `
invariant gl_Position;
${deform}
in vec3 aTemplate;
in vec4 aMask;
in vec4 aHair;
out vec3 vWorld;
out vec3 vNormal;
out vec3 vTemplate;
out vec2 vUv;
out vec4 vMask;
out vec4 vHair;

void main() {
  vec3 p = position;
  vec3 n = normal;
  deform(p, n);
  vWorld = p;
  vNormal = n;
  vTemplate = aTemplate;
  vUv = uv;
  vMask = aMask;
  vHair = vec4(aHair.x, (aHair.yzw * 2.0 - 1.0 - 1.0 / 255.0) * 2.0);
  gl_Position = projectionMatrix * viewMatrix * vec4(p, 1.0);
}
`;

/** `Appearance::skin_color` in Rust implements the same tissue model. */
export const skinFragment = /* glsl */ `
precision highp float;
${lighting}
uniform sampler2D uTissue;
uniform sampler2D uSurface;
uniform sampler2D uNormalMap;
uniform sampler2D uPores;
uniform float uMelanin;
uniform float uBlood;
uniform float uCarotene;
uniform float uVariation;
uniform float uFreckles;
uniform float uDetail;
uniform float uGloss;
uniform float uLipColor;
uniform vec3 uHairColor;
uniform float uScalp;
uniform float uPelt;
uniform vec3 uPeltColor;
uniform float uMouthOpen;
uniform float uPoreLevel;
uniform int uClay;
uniform vec3 uClayColor;
in vec3 vWorld;
in vec3 vNormal;
in vec3 vTemplate;
in vec2 vUv;
in vec4 vMask;
in vec4 vHair;
out vec4 outColor;

/** Light from one direction that gets past the hair. */
float pastHair(vec3 l) {
  return clamp(vHair.x + dot(vHair.yzw, l), 0.0, 1.0);
}

vec3 tissueColor(vec3 tissue, float freckleMap) {
  float freckle = freckleMap * uFreckles * (1.0 - 0.6 * uMelanin);
  float m = max(uMelanin * (0.35 + 1.30 * (0.5 + (tissue.g - 0.5) * uVariation)) + 0.26 * freckle, 0.0);
  float b = (0.36 + (tissue.r - 0.36) * uVariation) * (0.45 + 1.15 * uBlood) + 0.05 * freckle;
  float lip = tissue.b * (0.35 + 0.95 * uLipColor);
  vec3 melanin = m * vec3(1.15, 1.90, 2.55) + m * m * m * vec3(1.50, 1.20, 0.75);
  vec3 blood = b * vec3(0.16, 1.05, 0.92) + lip * vec3(0.22, 1.02, 0.80);
  return vec3(0.905, 0.800, 0.715) * exp(-(melanin + blood + uCarotene * vec3(0.0, 0.04, 0.42)));
}

vec3 bakedNormal(vec3 n) {
  vec3 q0 = dFdx(vWorld), q1 = dFdy(vWorld);
  vec2 s0 = dFdx(vUv), s1 = dFdy(vUv);
  vec3 q1p = cross(q1, n), q0p = cross(n, q0);
  vec3 t = q1p * s0.x + q0p * s1.x;
  vec3 b = q1p * s0.y + q0p * s1.y;
  float det = max(dot(t, t), dot(b, b));
  float k = det == 0.0 ? 0.0 : inversesqrt(det);
  vec2 m = (texture(uNormalMap, vUv).xy * 2.0 - 1.0) * uDetail * 1.5;
  return normalize(n + (t * m.x + b * m.y) * k);
}

/** Tiled relief projected along the axes of the template head. */
vec4 pores(vec3 n) {
  vec3 w = pow(abs(n), vec3(4.0));
  w /= w.x + w.y + w.z;
  vec3 q = vTemplate / 0.0165;
  vec3 x = texture(uPores, q.zy).xyz, y = texture(uPores, q.xz).xyz, z = texture(uPores, q.xy).xyz;
  vec3 slope = vec3(0.0, x.y - 0.5, x.x - 0.5) * w.x + vec3(y.x - 0.5, 0.0, y.y - 0.5) * w.y + vec3(z.x - 0.5, z.y - 0.5, 0.0) * w.z;
  return vec4(slope * 2.0, dot(vec3(x.z, y.z, z.z), w));
}

void main() {
  vec3 v = normalize(cameraPosition - vWorld);
  vec3 geo = normalize(vNormal) * (gl_FrontFacing ? 1.0 : -1.0);

  if (uClay == 1) {
    vec3 c = skyColor(geo) * 0.9;
    float shade = keyShadow(vWorld, geo, 5.0);
    for (int i = 0; i < uLightCount; i++) {
      float s = i == 0 ? shade : 1.0;
      c += uLightColor[i] * lobeIrradiance(dot(geo, uLightDir[i]), uLightSharp[i]) * s;
      c += uLightColor[i] * specular(geo, v, uLightDir[i], 0.52, uLightSharp[i], 0.04) * s;
    }
    float ao = texture(uSurface, vUv).g;
    outColor = vec4(present(c * uClayColor * mix(0.55, 1.0, ao)), 1.0);
    return;
  }

  vec3 tissue = texture(uTissue, vUv).rgb;
  vec3 surface = texture(uSurface, vUv).rgb;
  float lips = tissue.b;
  float wet = smoothstep(0.35, 0.0, surface.g) * vMask.z;
  float ao = mix(surface.g, max(surface.g, 0.55), uMouthOpen * vMask.z * smoothstep(0.02, 0.12, surface.g));
  vec3 albedo = tissueColor(tissue, surface.b);

  vec3 n = bakedNormal(geo);
  float cavity = 1.0;
  if (uPoreLevel > 0.0) {
    vec4 relief = pores(geo);
    float oily = smoothstep(0.35, 0.62, surface.r);
    float amount = uDetail * uPoreLevel * (0.13 + 0.10 * oily) * (1.0 - 0.8 * lips) * (1.0 - vMask.x * uScalp);
    vec3 slope = relief.xyz - geo * dot(relief.xyz, geo);
    n = normalize(n + slope * amount);
    cavity = mix(1.0, relief.w, 0.55 * uDetail * uPoreLevel * (1.0 - lips));
  }
  float scalp = vMask.x * uScalp;
  albedo = mix(albedo, uHairColor * 0.55 + albedo * 0.10, scalp * 0.92);
  // Short undercoat below the drawn fur.
  albedo = mix(albedo, uPeltColor * 0.55 + albedo * 0.10, uPelt * (1.0 - lips) * (1.0 - vMask.y));
  albedo *= mix(1.0, cavity, 0.16);

  float rough = clamp(0.74 - surface.r * (0.30 + 0.75 * uGloss), 0.22, 0.9);
  // Relief lost to minification comes back as roughness.
  vec3 dn = fwidth(n);
  rough = sqrt(clamp(rough * rough + 0.35 * dot(dn, dn), 0.0, 1.0));
  rough = mix(rough, 0.24, wet);
  float gloss = mix(1.0, cavity, 0.8) * (1.0 - 0.7 * scalp);

  // Light scatters farther where the surface curves tightly.
  float curvature = clamp(length(fwidth(geo)) / max(length(fwidth(vWorld)), 1e-6) * 0.0022, 0.0, 0.9);
  float pale = 1.0 - 0.55 * uMelanin;
  vec3 scatter = vec3(1.0, 0.34, 0.20) * (0.10 + 0.55 * curvature) * pale;
  vec3 nr = normalize(mix(n, geo, 0.85)), ng = normalize(mix(n, geo, 0.45)), nb = normalize(mix(n, geo, 0.30));

  vec3 diffuse = vec3(0.0);
  vec3 shine = vec3(0.0);
  float shade = keyShadow(vWorld, geo, 5.0);
  vec3 soft = pow(vec3(shade), vec3(0.62, 0.95, 1.05));
  for (int i = 0; i < uLightCount; i++) {
    vec3 l = uLightDir[i];
    vec3 wide = 1.0 / (1.0 / uLightSharp[i] + scatter);
    vec3 e = vec3(lobeIrradiance(dot(nr, l), wide.r), lobeIrradiance(dot(ng, l), wide.g), lobeIrradiance(dot(nb, l), wide.b));
    // The key light has shadow maps.
    float past = i == 0 ? 1.0 : pastHair(l);
    vec3 s = i == 0 ? soft : vec3(mix(0.55, 1.0, ao) * past);
    diffuse += uLightColor[i] * e * s;
    // Ears glow when lit from behind.
    float back = pow(clamp(dot(v, -normalize(l + geo * 0.35)), 0.0, 1.0), 3.0);
    diffuse += uLightColor[i] * vec3(0.85, 0.13, 0.05) * back * vMask.y * 0.55 * pale * past;
    float lobe = 0.80 * specular(n, v, l, rough, uLightSharp[i], 0.028) + 0.20 * specular(n, v, l, rough * 0.62, uLightSharp[i], 0.028);
    shine += uLightColor[i] * lobe * 3.14159265 * (i == 0 ? shade : mix(0.4, 1.0, ao) * past) * gloss;
  }
  // Occluded skin turns red rather than gray.
  vec3 bounce = pow(vec3(clamp(ao, 0.0, 1.0)), 1.0 - 0.45 * albedo);
  diffuse *= mix(vec3(1.0), bounce, 0.55);
  float bare = mix(0.08, 1.0, vHair.x);
  diffuse += skyColor(nr) * bounce * bare;

  float nv = clamp(dot(n, v), 0.0, 1.0);
  float open = clamp(pow(nv + ao, exp2(-16.0 * rough - 1.0)) - 1.0 + ao, 0.0, 1.0);
  shine += skyColor(reflect(-v, n)) * ambientSpecular(nv, rough, 0.028) * open * gloss * bare;
  // Vellus hair catches light at grazing angles.
  diffuse += skyColor(n) * pow(1.0 - nv, 4.0) * 0.22 * ao * (1.0 - lips) * bare;

  outColor = vec4(present(albedo * diffuse + shine), 1.0);
}
`;

export const capVertex = /* glsl */ `
${deform}
out vec3 vNormal;
void main() {
  vec3 p = position;
  vec3 n = normal;
  deform(p, n);
  vNormal = n;
  gl_Position = projectionMatrix * viewMatrix * vec4(p, 1.0);
}
`;

export const capFragment = /* glsl */ `
precision highp float;
${lighting}
out vec4 outColor;
void main() {
  outColor = vec4(present(vec3(0.045, 0.043, 0.042) * (skyColor(vec3(0.0, -1.0, 0.0)) + 0.6)), 1.0);
}
`;

export const depthVertex = /* glsl */ `
invariant gl_Position;
${deform}
void main() {
  vec3 p = position;
  vec3 n = normal;
  deform(p, n);
  gl_Position = projectionMatrix * viewMatrix * vec4(p, 1.0);
}
`;

export const depthFragment = /* glsl */ `
precision highp float;
out vec4 outColor;
void main() { outColor = vec4(1.0); }
`;

export const wireFragment = /* glsl */ `
precision highp float;
uniform vec4 uLine;
out vec4 outColor;
void main() { outColor = uLine; }
`;
