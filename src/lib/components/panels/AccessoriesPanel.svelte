<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import * as THREE from 'three';
  import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';

  let host: HTMLDivElement;
  let bone = $state(2);
  let model = $state(19086);
  let ox = $state(0.12), oy = $state(0.02), oz = $state(0.0);
  let rx = $state(0), ry = $state(0), rz = $state(0);
  let sx = $state(1), sy = $state(1), sz = $state(1);

  const bones = [
    'Spine', 'Head', 'Left upper arm', 'Right upper arm', 'Left hand', 'Right hand',
    'Left thigh', 'Right thigh', 'Left foot', 'Right foot', 'Right calf', 'Left calf',
    'Left forearm', 'Right forearm', 'Left clavicle', 'Right clavicle', 'Neck', 'Jaw'
  ];

  // rough local attach points on mannequin (Three space, Y up)
  const bonePos: Record<number, [number, number, number]> = {
    1: [0, 1.1, 0],
    2: [0, 1.55, 0.05],
    3: [-0.35, 1.35, 0],
    4: [0.35, 1.35, 0],
    5: [-0.55, 1.05, 0],
    6: [0.55, 1.05, 0],
    7: [-0.15, 0.7, 0],
    8: [0.15, 0.7, 0],
    9: [-0.15, 0.15, 0.05],
    10: [0.15, 0.15, 0.05],
    11: [0.15, 0.4, 0],
    12: [-0.15, 0.4, 0],
    13: [-0.45, 1.2, 0],
    14: [0.45, 1.2, 0],
    15: [-0.2, 1.45, 0],
    16: [0.2, 1.45, 0],
    17: [0, 1.48, 0.02],
    18: [0, 1.42, 0.08]
  };

  let renderer: THREE.WebGLRenderer;
  let scene: THREE.Scene;
  let camera: THREE.PerspectiveCamera;
  let controls: OrbitControls;
  let accMesh: THREE.Mesh;
  let anim = 0;

  function buildMannequin() {
    const g = new THREE.Group();
    const skin = new THREE.MeshStandardMaterial({ color: 0xc4a574, roughness: 0.7 });
    const cloth = new THREE.MeshStandardMaterial({ color: 0x3a5a8c, roughness: 0.8 });
    const pants = new THREE.MeshStandardMaterial({ color: 0x2a2e38, roughness: 0.85 });

    const torso = new THREE.Mesh(new THREE.CapsuleGeometry(0.22, 0.45, 6, 12), cloth);
    torso.position.y = 1.15;
    g.add(torso);

    const head = new THREE.Mesh(new THREE.SphereGeometry(0.16, 16, 12), skin);
    head.position.y = 1.58;
    g.add(head);

    const addLimb = (mat: THREE.Material, y: number, x: number, len: number, r = 0.07) => {
      const m = new THREE.Mesh(new THREE.CapsuleGeometry(r, len, 4, 8), mat);
      m.position.set(x, y, 0);
      g.add(m);
      return m;
    };
    addLimb(skin, 1.15, -0.32, 0.35);
    addLimb(skin, 1.15, 0.32, 0.35);
    addLimb(pants, 0.55, -0.12, 0.4, 0.09);
    addLimb(pants, 0.55, 0.12, 0.4, 0.09);
    addLimb(skin, 0.18, -0.12, 0.12, 0.06);
    addLimb(skin, 0.18, 0.12, 0.12, 0.06);

    // markers for bones
    for (const [k, pos] of Object.entries(bonePos)) {
      const dot = new THREE.Mesh(
        new THREE.SphereGeometry(0.03, 8, 8),
        new THREE.MeshBasicMaterial({ color: Number(k) === bone ? 0xff7a2f : 0x5b9cff })
      );
      dot.position.set(...pos);
      dot.name = `bone_${k}`;
      g.add(dot);
    }
    return g;
  }

  function updateAcc() {
    if (!accMesh) return;
    const base = bonePos[bone] || [0, 1.1, 0];
    accMesh.position.set(base[0] + ox, base[1] + oz, base[2] + oy);
    accMesh.rotation.set(
      THREE.MathUtils.degToRad(rx),
      THREE.MathUtils.degToRad(rz),
      THREE.MathUtils.degToRad(ry)
    );
    accMesh.scale.set(sx * 0.15, sy * 0.15, sz * 0.15);
  }

  $effect(() => {
    void bone; void ox; void oy; void oz; void rx; void ry; void rz; void sx; void sy; void sz;
    updateAcc();
  });

  const code = $derived(
    `SetPlayerAttachedObject(playerid, 0, ${model}, ${bone}, ${ox}, ${oy}, ${oz}, ${rx}, ${ry}, ${rz}, ${sx}, ${sy}, ${sz});`
  );

  onMount(() => {
    scene = new THREE.Scene();
    scene.background = new THREE.Color(0x12161e);
    camera = new THREE.PerspectiveCamera(45, 1, 0.1, 100);
    camera.position.set(1.8, 1.6, 2.4);
    renderer = new THREE.WebGLRenderer({ antialias: true });
    renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
    host.appendChild(renderer.domElement);
    Object.assign(renderer.domElement.style, { width: '100%', height: '100%', borderRadius: '12px' });

    controls = new OrbitControls(camera, renderer.domElement);
    controls.target.set(0, 1.0, 0);
    controls.update();

    scene.add(new THREE.AmbientLight(0xffffff, 0.55));
    const d = new THREE.DirectionalLight(0xffffff, 1);
    d.position.set(3, 5, 2);
    scene.add(d);

    scene.add(buildMannequin());
    accMesh = new THREE.Mesh(
      new THREE.BoxGeometry(1, 1, 1),
      new THREE.MeshStandardMaterial({ color: 0xff7a2f, emissive: 0x331100 })
    );
    scene.add(accMesh);
    updateAcc();

    const floor = new THREE.Mesh(
      new THREE.CircleGeometry(1.2, 32),
      new THREE.MeshStandardMaterial({ color: 0x1a1e26 })
    );
    floor.rotation.x = -Math.PI / 2;
    scene.add(floor);

    const ro = new ResizeObserver(() => {
      const w = host.clientWidth;
      const h = host.clientHeight;
      camera.aspect = w / Math.max(1, h);
      camera.updateProjectionMatrix();
      renderer.setSize(w, h, false);
    });
    ro.observe(host);

    const tick = () => {
      anim = requestAnimationFrame(tick);
      controls.update();
      renderer.render(scene, camera);
    };
    tick();

    return () => ro.disconnect();
  });

  onDestroy(() => {
    cancelAnimationFrame(anim);
    controls?.dispose();
    renderer?.dispose();
    renderer?.domElement?.remove();
  });
</script>

<div class="panel">
  <h2>Аксессуары · 3D скин</h2>
  <div class="grid">
    <div class="form">
      <label>Model ID <input type="number" bind:value={model} /></label>
      <label>Bone
        <select bind:value={bone}>
          {#each bones as b, i}<option value={i + 1}>{i + 1}. {b}</option>{/each}
        </select>
      </label>
      <div class="xyz">
        <label>off X <input type="number" step="0.01" bind:value={ox} /></label>
        <label>off Y <input type="number" step="0.01" bind:value={oy} /></label>
        <label>off Z <input type="number" step="0.01" bind:value={oz} /></label>
      </div>
      <div class="xyz">
        <label>rot X <input type="number" step="1" bind:value={rx} /></label>
        <label>rot Y <input type="number" step="1" bind:value={ry} /></label>
        <label>rot Z <input type="number" step="1" bind:value={rz} /></label>
      </div>
      <div class="xyz">
        <label>scale X <input type="number" step="0.05" bind:value={sx} /></label>
        <label>scale Y <input type="number" step="0.05" bind:value={sy} /></label>
        <label>scale Z <input type="number" step="0.05" bind:value={sz} /></label>
      </div>
      <pre class="code">{code}</pre>
    </div>
    <div class="view" bind:this={host}></div>
  </div>
</div>

<style>
  .panel { padding: 16px; overflow: auto; flex: 1; display: flex; flex-direction: column; min-height: 0; }
  h2 { margin-bottom: 12px; font-size: 16px; }
  .grid { flex: 1; display: grid; grid-template-columns: 280px 1fr; gap: 16px; min-height: 360px; }
  .form { display: flex; flex-direction: column; gap: 8px; }
  label { font-size: 12px; color: var(--text-muted); display: flex; flex-direction: column; gap: 4px; }
  input, select { padding: 6px 8px; border-radius: 6px; border: 1px solid var(--border); background: var(--bg-panel); color: var(--text); }
  .xyz { display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 6px; }
  .view { min-height: 360px; border: 1px solid var(--border); border-radius: 12px; overflow: hidden; background: #12161e; }
  .code { margin-top: 8px; padding: 10px; background: #0a0c10; border-radius: 8px; font-size: 11px; overflow: auto; }
</style>
