// 3D ToF depth frustum (Armature Studio). Supports 4x4 and 8x8 zone grids.
// Brand ramp: near = signal orange (brightest highlight only), mid = bone, far = mid-tone.
import * as THREE from './vendor/three/three.module.js';
import { OrbitControls } from './vendor/three/addons/OrbitControls.js';

const FOV_DEG = 45;
const MAX_M = 2.2;
const C_NEAR = new THREE.Color('#E0703A');
const C_MID = new THREE.Color('#EDE6D6');
const C_FAR = new THREE.Color('#6D6A63');
const C_NONE = new THREE.Color('#2a2926');

function depthColor(mm, out) {
  if (!Number.isFinite(mm) || mm <= 0) return out.copy(C_NONE);
  const t = Math.max(0, Math.min(1, (mm - 80) / 1400));
  return t < 0.25 ? out.lerpColors(C_NEAR, C_MID, t / 0.25) : out.lerpColors(C_MID, C_FAR, (t - 0.25) / 0.75);
}

export class Tof3D {
  constructor(canvas) {
    this.canvas = canvas;
    this.dirty = true;
    this._dead = false;
    this._lost = false;
    this._onScreen = true;
    this._n = 0;

    this.renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: true });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 1.5));
    this.renderer.setClearColor(0x000000, 0);
    canvas.addEventListener('webglcontextlost', (e) => { e.preventDefault(); this._lost = true; });
    canvas.addEventListener('webglcontextrestored', () => { this._lost = false; this.dirty = true; });

    this.scene = new THREE.Scene();
    this.camera = new THREE.PerspectiveCamera(38, 1, 0.02, 12);
    this.camera.position.set(1.25, 0.9, 1.4);

    this.controls = new OrbitControls(this.camera, canvas);
    this.controls.enableDamping = true;
    this.controls.enablePan = false;
    this.controls.minDistance = 0.6;
    this.controls.maxDistance = 5;
    this.controls.target.set(0, 0, -0.8);
    this.controls.addEventListener('change', () => { this.dirty = true; });

    const grid = new THREE.GridHelper(2.4, 12, 0x6d6a63, 0x2f2e2a);
    grid.position.set(0, -0.6, -1.1);
    this.scene.add(grid);

    // Sensor body at the origin
    this.origin = new THREE.Mesh(new THREE.BoxGeometry(0.06, 0.04, 0.03), new THREE.MeshBasicMaterial({ color: 0xede6d6 }));
    this.scene.add(this.origin);

    // Field-of-view frustum outline + 0.5 m range rings so depth is readable
    const tan = Math.tan(THREE.MathUtils.degToRad(FOV_DEG / 2));
    const fr = [];
    const corners = [[-1, -1], [1, -1], [1, 1], [-1, 1]].map(([x, y]) => new THREE.Vector3(x * tan * MAX_M, y * tan * MAX_M, -MAX_M));
    for (const c of corners) fr.push(new THREE.Vector3(), c);
    for (const d of [0.5, 1.0, 1.5, MAX_M]) {
      const q = [[-1, -1], [1, -1], [1, 1], [-1, 1]].map(([x, y]) => new THREE.Vector3(x * tan * d, y * tan * d, -d));
      for (let i = 0; i < 4; i++) fr.push(q[i], q[(i + 1) % 4]);
    }
    this.frustum = new THREE.LineSegments(new THREE.BufferGeometry().setFromPoints(fr),
      new THREE.LineBasicMaterial({ color: 0xede6d6, transparent: true, opacity: 0.14 }));
    this.scene.add(this.frustum);

    this.tileMat = new THREE.MeshBasicMaterial({ side: THREE.DoubleSide });
    this.rayMat = new THREE.LineBasicMaterial({ color: 0xede6d6, transparent: true, opacity: 0.12 });

    if (typeof IntersectionObserver !== 'undefined') {
      this._io = new IntersectionObserver((es) => {
        for (const e of es) this._onScreen = e.isIntersecting;
        if (this._onScreen) this.dirty = true;
      });
      this._io.observe(canvas);
    }
    this._resize = new ResizeObserver(() => this.resize());
    this._resize.observe(canvas);
    this._loop = this._loop.bind(this);
    this.resize();
    requestAnimationFrame(this._loop);
  }

  _build(n) {
    // (Re)build geometry for an n*n zone sensor (VL53L5CX runs 4x4 or 8x8).
    if (this.tiles) { this.scene.remove(this.tiles, this.rays); this.tiles.geometry.dispose(); this.rays.geometry.dispose(); }
    const side = Math.sqrt(n);
    const tile = 0.44 / side;
    this.tiles = new THREE.InstancedMesh(new THREE.PlaneGeometry(tile, tile), this.tileMat, n);
    this.tiles.count = 0; // nothing drawn until first frame of data
    const rayGeo = new THREE.BufferGeometry();
    rayGeo.setAttribute('position', new THREE.BufferAttribute(new Float32Array(n * 6), 3));
    this.rays = new THREE.LineSegments(rayGeo, this.rayMat);
    this.scene.add(this.tiles, this.rays);
    this._n = n;
  }

  setGrid(cellsMm) {
    if (!Array.isArray(cellsMm)) return;
    const n = cellsMm.length >= 64 ? 64 : cellsMm.length >= 16 ? 16 : 0;
    if (!n) return;
    if (n !== this._n) this._build(n);
    const side = Math.sqrt(n), mid = (side - 1) / 2;
    const tan = Math.tan(THREE.MathUtils.degToRad(FOV_DEG / 2));
    const dummy = new THREE.Object3D(), col = new THREE.Color();
    const rp = this.rays.geometry.attributes.position.array;
    for (let i = 0; i < n; i++) {
      const r = Math.floor(i / side), c = i % side, mm = cellsMm[i];
      const valid = Number.isFinite(mm) && mm > 0;
      const z = valid ? Math.min(MAX_M, Math.max(0.06, mm / 1000)) : 0.06;
      const x = ((c - mid) / mid) * tan * z, y = ((mid - r) / mid) * tan * z;
      dummy.position.set(x, y, -z);
      const s = valid ? Math.max(0.4, z * 1.1) : 0.0001;
      dummy.scale.set(s, s, s);
      dummy.updateMatrix();
      this.tiles.setMatrixAt(i, dummy.matrix);
      this.tiles.setColorAt(i, depthColor(mm, col));
      rp.set(valid ? [0, 0, 0, x, y, -z] : [0, 0, 0, 0, 0, 0], i * 6);
    }
    this.tiles.count = n;
    this.tiles.instanceMatrix.needsUpdate = true;
    if (this.tiles.instanceColor) this.tiles.instanceColor.needsUpdate = true;
    this.rays.geometry.attributes.position.needsUpdate = true;
    this.dirty = true;
  }

  resize() {
    const w = this.canvas.clientWidth, h = this.canvas.clientHeight;
    if (!w || !h) return;
    this.camera.aspect = w / h;
    this.camera.updateProjectionMatrix();
    this.renderer.setSize(w, h, false);
    this.dirty = true;
  }

  _loop() {
    if (this._dead) return;
    if (this.controls.update()) this.dirty = true;
    if (this.dirty && !this._lost && !document.hidden && this._onScreen && this.canvas.offsetParent !== null) {
      this.renderer.render(this.scene, this.camera);
      this.dirty = false;
    }
    requestAnimationFrame(this._loop);
  }

  dispose() {
    this._dead = true;
    this._resize.disconnect();
    if (this._io) this._io.disconnect();
    this.controls.dispose();
    this.scene.traverse((o) => { o.geometry?.dispose(); o.material?.dispose(); });
    this.renderer.dispose();
    this.renderer.forceContextLoss();
  }
}
