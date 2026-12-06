<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { appSettings } from '$lib/stores/app';
  import { invoke } from '@tauri-apps/api/core';
  import Move from '@lucide/svelte/icons/move';
  import Box from '@lucide/svelte/icons/box';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import * as THREE from 'three';
  import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
  import { TransformControls } from 'three/examples/jsm/controls/TransformControls.js';

  type DffMesh = {
    name: string;
    positions: number[];
    normals: number[];
    uvs: number[];
    indices: number[];
  };

  type MapObj = {
    id: number;
    name: string;
    modelId: number;
    x: number;
    y: number;
    z: number;
    rx: number;
    ry: number;
    rz: number;
    mesh?: THREE.Object3D;
  };

  type AssetLists = {
    objects: string[];
    vehicles: string[];
    peds: string[];
  };

  let host: HTMLDivElement;
  let listEl: HTMLDivElement;
  let renderer: THREE.WebGLRenderer;
  let scene: THREE.Scene;
  let camera: THREE.PerspectiveCamera;
  let orbit: OrbitControls;
  let transform: TransformControls;
  let transformHelper: THREE.Object3D;
  let anim = 0;
  let objects = $state<MapObj[]>([]);
  let selected = $state<number | null>(null);
  let tool = $state<'select' | 'place'>('select');
  let placeName = $state('object');
  let placeModelId = $state(0);
  let nextId = 1;
  let assetTab = $state<'objects' | 'vehicles' | 'peds'>('objects');
  let assets = $state<AssetLists | null>(null);
  let assetErr = $state('');
  let loading = $state(false);
  let filter = $state('');
  let status = $state('Готов');
  let dragOver = $state(false);
  let meshCache = new Map<string, THREE.BufferGeometry>();
  let keys = new Set<string>();

  const raycaster = new THREE.Raycaster();
  const pointer = new THREE.Vector2();
  const groundPlane = new THREE.Plane(new THREE.Vector3(0, 1, 0), 0);

  function gtaToThree(x: number, y: number, z: number) {
    return new THREE.Vector3(x, z, -y);
  }
  function threeToGta(v: THREE.Vector3) {
    return { x: v.x, y: -v.z, z: v.y };
  }

  function parseAssetLabel(label: string) {
    const m = label.match(/^(.*?)\s*\((\d+)\)\s*$/);
    if (m) return { name: m[1].trim(), id: Number(m[2]) };
    return { name: label.replace(/\.dff$/i, ''), id: 0 };
  }

  function geometryFromDff(m: DffMesh): THREE.BufferGeometry {
    const geo = new THREE.BufferGeometry();
    geo.setAttribute('position', new THREE.Float32BufferAttribute(m.positions, 3));
    if (m.normals?.length === m.positions.length) {
      geo.setAttribute('normal', new THREE.Float32BufferAttribute(m.normals, 3));
    } else {
      geo.computeVertexNormals();
    }
    if (m.uvs?.length >= (m.positions.length / 3) * 2) {
      geo.setAttribute('uv', new THREE.Float32BufferAttribute(m.uvs, 2));
    }
    geo.setIndex(m.indices);
    geo.computeBoundingSphere();
    return geo;
  }

  async function getGeometry(modelName: string): Promise<THREE.BufferGeometry> {
    const key = modelName.toLowerCase();
    if (meshCache.has(key)) return meshCache.get(key)!;
    const root = $appSettings.gta_sa_path;
    if (!root) throw new Error('Нет пути GTA SA');
    status = `DFF ${modelName}…`;
    const mesh = await invoke<DffMesh>('load_gta_dff_mesh', {
      gtaRoot: root,
      modelName
    });
    const geo = geometryFromDff(mesh);
    meshCache.set(key, geo);
    status = `OK ${modelName} (${mesh.indices.length / 3} tris)`;
    return geo;
  }

  function makeFallback(name: string, modelId: number) {
    const hue = (Math.abs(modelId) * 47) % 360;
    const mat = new THREE.MeshStandardMaterial({
      color: new THREE.Color(`hsl(${hue}, 55%, 55%)`),
      roughness: 0.7
    });
    return new THREE.Mesh(new THREE.BoxGeometry(4, 4, 4), mat);
  }

  async function makeObjectMesh(name: string, modelId: number) {
    try {
      const geo = await getGeometry(name);
      const mat = new THREE.MeshStandardMaterial({
        color: 0xcccccc,
        roughness: 0.75,
        metalness: 0.05,
        side: THREE.DoubleSide
      });
      const mesh = new THREE.Mesh(geo, mat);
      mesh.castShadow = true;
      mesh.receiveShadow = true;
      return mesh;
    } catch (e) {
      console.warn('DFF load failed', name, e);
      status = `Proxy: ${name} (${e})`;
      return makeFallback(name, modelId);
    }
  }

  function syncMesh(obj: MapObj) {
    if (!obj.mesh) return;
    obj.mesh.position.copy(gtaToThree(obj.x, obj.y, obj.z));
    obj.mesh.rotation.set(
      THREE.MathUtils.degToRad(obj.rx),
      THREE.MathUtils.degToRad(-obj.rz),
      THREE.MathUtils.degToRad(-obj.ry)
    );
  }

  function selectObj(id: number | null) {
    selected = id;
    const o = objects.find((x) => x.id === id);
    if (o?.mesh && transform) {
      transform.attach(o.mesh);
      transform.visible = true;
    } else if (transform) {
      transform.detach();
      transform.visible = false;
    }
  }

  async function placeAt(gta: { x: number; y: number; z: number }, name?: string, modelId?: number) {
    const n = name ?? placeName;
    const mid = modelId ?? placeModelId;
    const mesh = await makeObjectMesh(n, mid);
    scene.add(mesh);
    const obj: MapObj = {
      id: nextId++,
      name: n,
      modelId: mid,
      x: gta.x,
      y: gta.y,
      z: gta.z,
      rx: 0,
      ry: 0,
      rz: 0,
      mesh
    };
    syncMesh(obj);
    objects = [...objects, obj];
    selectObj(obj.id);
    tool = 'select';
  }

  function deleteSelected() {
    if (selected == null) return;
    const o = objects.find((x) => x.id === selected);
    if (o?.mesh) {
      transform?.detach();
      scene.remove(o.mesh);
    }
    objects = objects.filter((x) => x.id !== selected);
    selected = null;
  }

  function onClick(e: MouseEvent) {
    if (e.button !== 0 || transform?.dragging) return;
    const rect = host.getBoundingClientRect();
    pointer.x = ((e.clientX - rect.left) / rect.width) * 2 - 1;
    pointer.y = -((e.clientY - rect.top) / rect.height) * 2 + 1;
    raycaster.setFromCamera(pointer, camera);

    if (tool === 'place') {
      const hit = new THREE.Vector3();
      if (raycaster.ray.intersectPlane(groundPlane, hit)) placeAt(threeToGta(hit));
      return;
    }
    const meshes = objects.map((o) => o.mesh).filter(Boolean) as THREE.Object3D[];
    const hits = raycaster.intersectObjects(meshes, true);
    if (hits.length) {
      let obj: THREE.Object3D | null = hits[0].object;
      while (obj && !objects.some((o) => o.mesh === obj)) obj = obj.parent;
      const found = objects.find((o) => o.mesh === obj);
      if (found) selectObj(found.id);
    }
  }

  function onDrop(e: DragEvent) {
    e.preventDefault();
    e.stopPropagation();
    dragOver = false;
    const raw =
      e.dataTransfer?.getData('application/x-samp-model') ||
      e.dataTransfer?.getData('text/plain') ||
      '';
    if (!raw) return;
    const { name, id } = parseAssetLabel(raw);
    placeName = name;
    placeModelId = id;
    const rect = host.getBoundingClientRect();
    pointer.x = ((e.clientX - rect.left) / rect.width) * 2 - 1;
    pointer.y = -((e.clientY - rect.top) / rect.height) * 2 + 1;
    raycaster.setFromCamera(pointer, camera);
    const hit = new THREE.Vector3();
    if (raycaster.ray.intersectPlane(groundPlane, hit)) {
      placeAt(threeToGta(hit), name, id);
    } else {
      placeAt({ x: 0, y: 0, z: 0 }, name, id);
    }
  }

  function loop() {
    anim = requestAnimationFrame(loop);
    // free-fly WASD relative to camera look
    if (camera && keys.size) {
      const speed = (keys.has('shift') ? 4 : 1.2) * (keys.has('control') ? 0.25 : 1);
      const forward = new THREE.Vector3();
      camera.getWorldDirection(forward);
      forward.y = 0;
      forward.normalize();
      const right = new THREE.Vector3().crossVectors(forward, new THREE.Vector3(0, 1, 0)).normalize();
      const up = new THREE.Vector3(0, 1, 0);
      if (keys.has('w')) camera.position.addScaledVector(forward, speed);
      if (keys.has('s')) camera.position.addScaledVector(forward, -speed);
      if (keys.has('a')) camera.position.addScaledVector(right, -speed);
      if (keys.has('d')) camera.position.addScaledVector(right, speed);
      if (keys.has('e') || keys.has(' ')) camera.position.addScaledVector(up, speed);
      if (keys.has('q') || keys.has('c')) camera.position.addScaledVector(up, -speed);
      orbit.target.copy(camera.position).add(forward.multiplyScalar(40));
    }
    if (selected != null && transform?.dragging) {
      const o = objects.find((x) => x.id === selected);
      if (o?.mesh) {
        const g = threeToGta(o.mesh.position);
        o.x = g.x;
        o.y = g.y;
        o.z = g.z;
        objects = [...objects];
      }
    }
    orbit?.update();
    renderer?.render(scene, camera);
  }

  function resize() {
    if (!host || !renderer || !camera) return;
    const w = host.clientWidth;
    const h = host.clientHeight;
    camera.aspect = w / Math.max(1, h);
    camera.updateProjectionMatrix();
    renderer.setSize(w, h, false);
  }

  async function loadAssets() {
    assetErr = '';
    const root = $appSettings.gta_sa_path;
    if (!root) {
      assetErr = 'Укажи путь GTA SA в Настройках';
      return;
    }
    loading = true;
    try {
      assets = await invoke<AssetLists>('gta_asset_lists', { gtaRoot: root, imgPath: null });
      status = `IDE: obj ${assets.objects.length} · veh ${assets.vehicles.length} · ped ${assets.peds.length}`;
    } catch (e) {
      assetErr = String(e);
    } finally {
      loading = false;
    }
  }

  const list = $derived.by(() => {
    if (!assets) return [] as string[];
    const src =
      assetTab === 'vehicles' ? assets.vehicles : assetTab === 'peds' ? assets.peds : assets.objects;
    const q = filter.toLowerCase();
    return (q ? src.filter((n) => n.toLowerCase().includes(q)) : src).slice(0, 1000);
  });

  const selObj = $derived(objects.find((o) => o.id === selected) ?? null);

  $effect(() => {
    if (selObj && !transform?.dragging) syncMesh(selObj);
  });

  $effect(() => {
    void $appSettings.gta_sa_path;
    if ($appSettings.gta_sa_path && !assets && !loading) loadAssets();
  });

  onMount(() => {
    scene = new THREE.Scene();
    scene.background = new THREE.Color(0x87b0d0);
    scene.fog = new THREE.Fog(0x87b0d0, 800, 5000);

    camera = new THREE.PerspectiveCamera(60, 1, 0.5, 20000);
    camera.position.set(80, 50, 80);

    renderer = new THREE.WebGLRenderer({ antialias: true });
    renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
    renderer.shadowMap.enabled = true;
    host.appendChild(renderer.domElement);
    Object.assign(renderer.domElement.style, { width: '100%', height: '100%', display: 'block' });

    orbit = new OrbitControls(camera, renderer.domElement);
    orbit.enableDamping = true;
    orbit.dampingFactor = 0.08;
    // no distance-based slowdown — keep pan/rotate consistent
    orbit.screenSpacePanning = true;
    orbit.enableZoom = true;
    orbit.zoomSpeed = 1.2;
    orbit.rotateSpeed = 0.9;
    orbit.panSpeed = 1.2;
    orbit.minDistance = 1;
    orbit.maxDistance = 20000;
    orbit.maxPolarAngle = Math.PI * 0.495;

    transform = new TransformControls(camera, renderer.domElement);
    transform.setSize(1.0);
    // Three r160+: add helper, not controls object itself
    transformHelper = transform.getHelper();
    scene.add(transformHelper);
    transform.addEventListener('dragging-changed', (ev) => {
      orbit.enabled = !(ev as unknown as { value: boolean }).value;
    });
    transform.visible = false;

    scene.add(new THREE.AmbientLight(0xb0c4de, 0.6));
    const sun = new THREE.DirectionalLight(0xfff5e6, 1.1);
    sun.position.set(200, 300, 100);
    scene.add(sun);
    scene.add(new THREE.HemisphereLight(0x87b0d0, 0x3a4a30, 0.4));

    const ground = new THREE.Mesh(
      new THREE.PlaneGeometry(8000, 8000),
      new THREE.MeshStandardMaterial({ color: 0x4a6b3a, roughness: 0.95 })
    );
    ground.rotation.x = -Math.PI / 2;
    ground.receiveShadow = true;
    scene.add(ground);
    scene.add(new THREE.GridHelper(2000, 100, 0x2a3a28, 0x3a5038));
    scene.add(new THREE.AxesHelper(30));

    resize();
    window.addEventListener('resize', resize);
    renderer.domElement.addEventListener('pointerdown', onClick as EventListener);

    const onKey = (e: KeyboardEvent) => {
      keys.add(e.key.toLowerCase());
    };
    const onKeyUp = (e: KeyboardEvent) => keys.delete(e.key.toLowerCase());
    window.addEventListener('keydown', onKey);
    window.addEventListener('keyup', onKeyUp);

    host.addEventListener('dragover', (e) => {
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
      dragOver = true;
    });
    host.addEventListener('dragleave', () => (dragOver = false));
    host.addEventListener('drop', onDrop);

    loop();
    if ($appSettings.gta_sa_path) loadAssets();

    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('keyup', onKeyUp);
    };
  });

  onDestroy(() => {
    cancelAnimationFrame(anim);
    window.removeEventListener('resize', resize);
    transform?.dispose();
    orbit?.dispose();
    renderer?.dispose();
    renderer?.domElement?.remove();
  });

  function exportCreateObject() {
    return objects
      .map(
        (o) =>
          `CreateObject(${o.modelId || 0}, ${o.x.toFixed(3)}, ${o.y.toFixed(3)}, ${o.z.toFixed(3)}, ${o.rx.toFixed(1)}, ${o.ry.toFixed(1)}, ${o.rz.toFixed(1)}); // ${o.name}`
      )
      .join('\n');
  }
</script>

<div class="map">
  <aside class="side">
    <div class="tools">
      <button class:active={tool === 'select'} onclick={() => (tool = 'select')} title="Select"><Move size={14} /></button>
      <button class:active={tool === 'place'} onclick={() => (tool = 'place')} title="Place"><Box size={14} /></button>
      <button onclick={() => transform?.setMode('translate')}>↔</button>
      <button onclick={() => transform?.setMode('rotate')}>⟳</button>
      <button
        onclick={() => {
          camera.position.set(80, 50, 80);
          orbit.target.set(0, 0, 0);
        }}
        title="Reset"><RotateCcw size={14} /></button
      >
      <button onclick={deleteSelected} title="Delete"><Trash2 size={14} /></button>
    </div>

    <div class="list-head">
      <span>{loading ? '…' : status}</span>
      <button class="mini" onclick={loadAssets}>Reload</button>
    </div>
    {#if assetErr}<div class="err">{assetErr}</div>{/if}

    <div class="tabs">
      <button class:active={assetTab === 'objects'} onclick={() => (assetTab = 'objects')}>Obj</button>
      <button class:active={assetTab === 'vehicles'} onclick={() => (assetTab = 'vehicles')}>Veh</button>
      <button class:active={assetTab === 'peds'} onclick={() => (assetTab = 'peds')}>NPC</button>
    </div>
    <input placeholder="Поиск…" bind:value={filter} />

    <div class="list" bind:this={listEl}>
      {#each list as name}
        <div
          class="row"
          draggable="true"
          role="listitem"
          ondragstart={(e) => {
            e.dataTransfer?.setData('application/x-samp-model', name);
            e.dataTransfer?.setData('text/plain', name);
            if (e.dataTransfer) e.dataTransfer.effectAllowed = 'copy';
            const p = parseAssetLabel(name);
            placeName = p.name;
            placeModelId = p.id;
          }}
          ondblclick={() => {
            const p = parseAssetLabel(name);
            placeName = p.name;
            placeModelId = p.id;
            placeAt({ x: 0, y: 0, z: 0 }, p.name, p.id);
          }}
        >
          {name}
        </div>
      {/each}
    </div>

    <div class="placed">
      <div class="placed-head">На сцене ({objects.length})</div>
      <div class="placed-list">
        {#each objects as o}
          <button
            class="prow"
            class:on={selected === o.id}
            onclick={() => selectObj(o.id)}
          >
            <span>{o.name}</span>
            <small>#{o.modelId}</small>
          </button>
        {/each}
        {#if objects.length === 0}
          <div class="hint">Перетащи модель сюда →</div>
        {/if}
      </div>
    </div>

    {#if selObj}
      <div class="insp">
        <b>{selObj.name}</b>
        <label>X <input type="number" step="0.1" bind:value={selObj.x} /></label>
        <label>Y <input type="number" step="0.1" bind:value={selObj.y} /></label>
        <label>Z <input type="number" step="0.1" bind:value={selObj.z} /></label>
      </div>
    {/if}

    <details class="exp">
      <summary>Export</summary>
      <pre>{exportCreateObject() || '// empty'}</pre>
    </details>
    <p class="note">WASD + Space/Q — полёт. Drag модель на сцену. DFF из gta3.img.</p>
  </aside>
  <div class="viewport" class:drag={dragOver} bind:this={host}>
    {#if dragOver}<div class="drop-hint">Брось модель</div>{/if}
  </div>
</div>

<style>
  .map { flex: 1; display: flex; min-height: 0; }
  .side {
    width: 300px; border-right: 1px solid var(--border); background: var(--bg-panel);
    display: flex; flex-direction: column; min-height: 0;
  }
  .tools { display: flex; gap: 3px; padding: 8px; border-bottom: 1px solid var(--border); }
  .tools button { flex: 1; display: grid; place-items: center; padding: 7px; border-radius: 6px; font-size: 12px; color: var(--text-dim); }
  .tools button.active { background: var(--accent-soft); color: var(--accent); }
  .list-head { display: flex; justify-content: space-between; padding: 8px 10px; font-size: 11px; color: var(--text-muted); gap: 6px; }
  .mini { font-size: 11px; padding: 2px 8px; border: 1px solid var(--border); border-radius: 6px; }
  .tabs { display: flex; gap: 4px; padding: 0 8px 6px; }
  .tabs button { flex: 1; padding: 4px; font-size: 11px; border-radius: 6px; color: var(--text-dim); }
  .tabs button.active { background: var(--accent-soft); color: var(--accent); }
  input { margin: 0 8px 8px; padding: 6px 8px; border-radius: 6px; border: 1px solid var(--border); background: var(--bg-elevated); color: var(--text); }
  .list { flex: 1; overflow: auto; min-height: 40px; max-height: 35%; }
  .row {
    display: block; width: 100%; text-align: left; padding: 6px 12px; font-size: 12px;
    color: var(--text-dim); cursor: grab; user-select: none;
  }
  .row:hover { background: var(--bg-elevated); color: var(--text); }
  .placed { border-top: 1px solid var(--border); max-height: 28%; display: flex; flex-direction: column; min-height: 0; }
  .placed-head { padding: 6px 10px; font-size: 11px; color: var(--text-muted); font-weight: 600; }
  .placed-list { overflow: auto; flex: 1; }
  .prow {
    display: flex; justify-content: space-between; width: 100%; padding: 5px 12px;
    font-size: 12px; color: var(--text-dim); text-align: left;
  }
  .prow.on, .prow:hover { background: var(--accent-soft); color: var(--text); }
  .hint { padding: 8px 12px; font-size: 12px; color: var(--text-muted); }
  .insp { padding: 8px 10px; border-top: 1px solid var(--border); display: flex; flex-direction: column; gap: 4px; font-size: 12px; }
  .insp label { display: flex; justify-content: space-between; color: var(--text-muted); }
  .insp input { width: 90px; margin: 0; }
  .exp { padding: 6px 10px; border-top: 1px solid var(--border); font-size: 11px; color: var(--text-muted); }
  .exp pre { max-height: 70px; overflow: auto; font-size: 10px; background: #0a0c10; padding: 6px; border-radius: 6px; }
  .note { padding: 6px 10px; font-size: 11px; color: var(--text-muted); }
  .err { padding: 4px 10px; font-size: 11px; color: #ffb4b0; }
  .viewport { flex: 1; min-width: 0; position: relative; background: #87b0d0; }
  .viewport.drag { outline: 2px dashed var(--accent); outline-offset: -8px; }
  .drop-hint {
    position: absolute; inset: 0; display: grid; place-items: center; z-index: 5;
    background: rgba(0,0,0,0.35); color: #fff; font-size: 18px; font-weight: 600; pointer-events: none;
  }
</style>
