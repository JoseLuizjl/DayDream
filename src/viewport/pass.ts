import { BufferAttribute, BufferGeometry, Mesh, OrthographicCamera, Scene, type ShaderMaterial, type WebGLRenderer, type WebGLRenderTarget } from "three";

export const TRIANGLE = new BufferGeometry().setAttribute("position", new BufferAttribute(new Float32Array([-1, -1, 0, 3, -1, 0, -1, 3, 0]), 3));

const scene = new Scene();
const camera = new OrthographicCamera();
const mesh = new Mesh<BufferGeometry, ShaderMaterial>(TRIANGLE);
mesh.frustumCulled = false;
scene.add(mesh);

/** Run a fragment shader over a whole target, or over the window. */
export function fill(gl: WebGLRenderer, material: ShaderMaterial, target: WebGLRenderTarget | null) {
  mesh.material = material;
  gl.setRenderTarget(target);
  gl.render(scene, camera);
  gl.setRenderTarget(null);
}
