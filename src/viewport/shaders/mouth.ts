import { deform } from "./deform";
import { lighting } from "./lighting";

export const mouthVertex = /* glsl */ `
${deform}
in vec4 aMask;
in float aDepth;
out vec3 vWorld;
out vec3 vNormal;
out vec2 vTint;
void main() {
  vec3 p = position;
  vec3 n = normal;
  deform(p, n);
  vWorld = p;
  vNormal = n;
  vTint = vec2(aMask.w, aDepth);
  gl_Position = projectionMatrix * viewMatrix * vec4(p, 1.0);
}
`;

/** Teeth, gums and tongue. Colors match `mouth_color` in the exporter. */
export const mouthFragment = /* glsl */ `
precision highp float;
${lighting}
uniform int uTongue;
uniform float uMouthOpen;
uniform int uClay;
uniform vec3 uClayColor;
in vec3 vWorld;
in vec3 vNormal;
in vec2 vTint;
out vec4 outColor;
void main() {
  vec3 n = normalize(vNormal);
  vec3 v = normalize(cameraPosition - vWorld);
  float enamel = uTongue == 1 ? 0.0 : smoothstep(0.3, 0.7, vTint.x);
  vec3 albedo = uTongue == 1 ? vec3(0.38, 0.105, 0.095) : mix(vec3(0.42, 0.13, 0.12), vec3(0.72, 0.66, 0.54), enamel);
  if (uClay == 1) albedo = uClayColor;
  // The lips and cheeks shade everything behind them.
  float open = smoothstep(0.45, 1.0, vTint.y) * mix(0.35, 0.85, uMouthOpen) + 0.05;
  float shade = keyShadow(vWorld, n, 6.0);
  vec3 diffuse = skyColor(n);
  vec3 shine = skyColor(reflect(-v, n)) * ambientSpecular(clamp(dot(n, v), 0.0, 1.0), 0.25, 0.04);
  for (int i = 0; i < uLightCount; i++) {
    float s = i == 0 ? mix(0.25, 1.0, shade) : 1.0;
    diffuse += uLightColor[i] * lobeIrradiance(dot(n, uLightDir[i]), 1.0 / (1.0 / uLightSharp[i] + 0.4)) * s;
    shine += uLightColor[i] * specular(n, v, uLightDir[i], 0.26, uLightSharp[i], 0.045) * 3.14159265 * s;
  }
  outColor = vec4(present((albedo * diffuse + shine * (uClay == 1 ? 0.2 : 0.8)) * open), 1.0);
}
`;
