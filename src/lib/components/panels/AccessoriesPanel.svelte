<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  // import * as THREE from 'three'; ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
  // import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'; ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
  import Shirt from '@lucide/svelte/icons/shirt';
  import FileCode2 from '@lucide/svelte/icons/file-code-2';
  import Eye from '@lucide/svelte/icons/eye';
  import PanelShell from '$lib/components/PanelShell.svelte';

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

  // Позиции костей на манекене
  const bonePos: Record<number, [number, number, number]> = {
    1: [0, 1.1, 0], 2: [0, 1.55, 0.05], 3: [-0.35, 1.35, 0], 4: [0.35, 1.35, 0],
    5: [-0.55, 1.05, 0], 6: [0.55, 1.05, 0], 7: [-0.15, 0.7, 0], 8: [0.15, 0.7, 0],
    9: [-0.15, 0.15, 0.05], 10: [0.15, 0.15, 0.05], 11: [0.15, 0.4, 0], 12: [-0.15, 0.4, 0],
    13: [-0.45, 1.2, 0], 14: [0.45, 1.2, 0], 15: [-0.2, 1.45, 0], 16: [0.2, 1.45, 0],
    17: [0, 1.48, 0.02], 18: [0, 1.42, 0.08]
  };

  // let renderer: THREE.WebGLRenderer;   ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
  // let scene: THREE.Scene;              ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
  // let camera: THREE.PerspectiveCamera; ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
  // let controls: OrbitControls;         ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
  // let accMesh: THREE.Mesh;             ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
  let anim = 0;

  function buildMannequin() {
    // const g = new THREE.Group();                                                         ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
    // const skin = new THREE.MeshStandardMaterial({ color: 0xc4a574, roughness: 0.7 });    ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
    // const cloth = new THREE.MeshStandardMaterial({ color: 0x3a5a8c, roughness: 0.8 });   ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
    // const pants = new THREE.MeshStandardMaterial({ color: 0x2a2e38, roughness: 0.85 });  ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!

    // const torso = new THREE.Mesh(new THREE.CapsuleGeometry(0.22, 0.45, 6, 12), cloth);
    // torso.position.y = 1.15; g.add(torso); ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!

    // const head = new THREE.Mesh(new THREE.SphereGeometry(0.16, 16, 12), skin); ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
    // head.position.y = 1.58; g.add(head); ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!

    // const addLimb = (mat: THREE.Material, y: number, x: number, len: number, r = 0.07) => { ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
    //   const m = new THREE.Mesh(new THREE.CapsuleGeometry(r, len, 4, 8), mat);
    //   m.position.set(x, y, 0); g.add(m);
    // };
    // addLimb(skin, 1.15, -0.32, 0.35);
    // addLimb(skin, 1.15, 0.32, 0.35);
    // addLimb(pants, 0.55, -0.12, 0.4, 0.09);
    // addLimb(pants, 0.55, 0.12, 0.4, 0.09);
    // addLimb(skin, 0.18, -0.12, 0.12, 0.06);
    // addLimb(skin, 0.18, 0.12, 0.12, 0.06);

    // Маркеры костей
    for (const [k, pos] of Object.entries(bonePos)) { 
      // const dot = new THREE.Mesh( // ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
      //   new THREE.SphereGeometry(0.03, 8, 8),
      //   new THREE.MeshBasicMaterial({ color: Number(k) === bone ? 0xff7a2f : 0x5b9cff })
      // );
      // dot.position.set(...pos);
      // dot.name = `bone_${k}`;
      // g.add(dot);
    }
    // return g;
  }

  function updateAcc() { // ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
    //if (!accMesh) return;
    const base = bonePos[bone] || [0, 1.1, 0];
    // accMesh.position.set(base[0] + ox, base[1] + oz, base[2] + oy);
    // accMesh.rotation.set(
    //   THREE.MathUtils.degToRad(rx),
    //   THREE.MathUtils.degToRad(rz),
    //   THREE.MathUtils.degToRad(ry)
    //);
    // accMesh.scale.set(sx * 0.15, sy * 0.15, sz * 0.15);
  }

  $effect(() => {
    void bone; void ox; void oy; void oz; void rx; void ry; void rz; void sx; void sy; void sz;
    updateAcc();
  });

  const code = $derived(
    `SetPlayerAttachedObject(playerid, 0, ${model}, ${bone}, ${ox}, ${oy}, ${oz}, ${rx}, ${ry}, ${rz}, ${sx}, ${sy}, ${sz});`
  );

  onMount(() => { // ИЗБАВЛЯЕМСЯ ОТ three.js так как у нас Vulkan (ash)!!!
    // scene = new THREE.Scene();
    // scene.background = new THREE.Color(0x12161e);
    // camera = new THREE.PerspectiveCamera(45, 1, 0.1, 100);
    // camera.position.set(1.8, 1.6, 2.4);
    // renderer = new THREE.WebGLRenderer({ antialias: true });
    // renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
    // host.appendChild(renderer.domElement);
    // Object.assign(renderer.domElement.style, { width: '100%', height: '100%', borderRadius: '12px' });

    // controls = new OrbitControls(camera, renderer.domElement);
    // controls.target.set(0, 1.0, 0);
    // controls.update();

    // scene.add(new THREE.AmbientLight(0xffffff, 0.55));
    // const d = new THREE.DirectionalLight(0xffffff, 1);
    // d.position.set(3, 5, 2);
    // scene.add(d);

    // scene.add(buildMannequin());
    // accMesh = new THREE.Mesh(
    //   new THREE.BoxGeometry(1, 1, 1),
    //   new THREE.MeshStandardMaterial({ color: 0xff7a2f, emissive: 0x331100 })
    // );
    // scene.add(accMesh);
    updateAcc();

    // const floor = new THREE.Mesh(
    //   // new THREE.CircleGeometry(1.2, 32),
    //   // new THREE.MeshStandardMaterial({ color: 0x1a1e26 })
    // );
    // floor.rotation.x = -Math.PI / 2;
    // scene.add(floor);

    const ro = new ResizeObserver(() => {
      const w = host.clientWidth;
      const h = host.clientHeight;
      // camera.aspect = w / Math.max(1, h);
      // camera.updateProjectionMatrix();
      // renderer.setSize(w, h, false);
    });
    ro.observe(host);

    const tick = () => {
      anim = requestAnimationFrame(tick);
      // controls.update();
      // renderer.render(scene, camera);
    };
    tick();

    return () => ro.disconnect();
  });

  onDestroy(() => {
    cancelAnimationFrame(anim);
    // controls?.dispose();
    // renderer?.dispose();
    // renderer?.domElement?.remove();
  });
</script>

<PanelShell icon={Shirt} title="Аксессуары персонажа" subtitle="Конструктор SetPlayerAttachedObject">
  <div class="grid">
    <!-- Форма параметров -->
    <div class="form-card">
      <div class="card-head"><Shirt size={14} /> Параметры</div>
      <label class="row">
        <span>Model ID</span>
        <input type="number" bind:value={model} />
      </label>
      <label class="row">
        <span>Bone</span>
        <select bind:value={bone}>
          {#each bones as b, i}<option value={i + 1}>{i + 1}. {b}</option>{/each}
        </select>
      </label>

      <div class="section-head">Offset</div>
      <div class="xyz">
        <label>X <input type="number" step="0.01" bind:value={ox} /></label>
        <label>Y <input type="number" step="0.01" bind:value={oy} /></label>
        <label>Z <input type="number" step="0.01" bind:value={oz} /></label>
      </div>

      <div class="section-head">Rotation</div>
      <div class="xyz">
        <label>X <input type="number" step="1" bind:value={rx} /></label>
        <label>Y <input type="number" step="1" bind:value={ry} /></label>
        <label>Z <input type="number" step="1" bind:value={rz} /></label>
      </div>

      <div class="section-head">Scale</div>
      <div class="xyz">
        <label>X <input type="number" step="0.05" bind:value={sx} /></label>
        <label>Y <input type="number" step="0.05" bind:value={sy} /></label>
        <label>Z <input type="number" step="0.05" bind:value={sz} /></label>
      </div>

      <div class="code-card">
        <div class="card-head"><FileCode2 size={14} /> Сгенерированный код</div>
        <pre class="code">{code}</pre>
      </div>
    </div>

    <!-- 3D Preview -->
    <div class="preview-col">
      <div class="preview-card">
        <div class="card-head"><Eye size={14} /> Превью</div>
        <div class="view" bind:this={host}></div>
        <div class="hint">СКМ — вращение · Колесо — зум</div>
      </div>
    </div>
  </div>
</PanelShell>

<style>
  .grid { display: grid; grid-template-columns: 320px 1fr; gap: 14px; min-height: 380px; flex: 1; }
  .form-card, .preview-card {
    background: var(--bg-panel); border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg); padding: 14px 16px;
    display: flex; flex-direction: column; gap: 10px;
  }
  .card-head {
    display: flex; align-items: center; gap: 7px;
    font-size: 10.5px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.5px; color: var(--text-muted);
    padding-bottom: 8px; border-bottom: 1px solid var(--border-soft);
  }
  .section-head {
    font-size: 10px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.6px; color: var(--accent); margin-top: 6px;
  }
  .row {
    display: flex; align-items: center; gap: 10px;
    font-size: 12px; color: var(--text-muted);
  }
  .row > span {
    min-width: 70px; font-size: 10.5px; font-weight: 700;
    text-transform: uppercase; letter-spacing: 0.5px;
  }
  .row input, .row select { flex: 1; padding: 7px 10px; font-size: 12.5px; }

  .xyz { display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 6px; }
  .xyz label {
    display: flex; flex-direction: column; gap: 3px;
    font-size: 10px; color: var(--text-muted); font-weight: 600;
  }
  .xyz input { padding: 6px 8px; font-size: 12px; text-align: right; }

  .code-card {
    background: var(--bg); border: 1px solid var(--border-soft);
    border-radius: var(--radius); padding: 10px 12px; margin-top: 4px;
  }
  .code-card .card-head { padding-bottom: 6px; }
  .code {
    margin: 0; padding: 4px 0 0;
    font-family: Consolas, 'Courier New', monospace; font-size: 11.5px;
    color: #b0b6c0; overflow: auto; white-space: pre-wrap; user-select: text;
  }

  .preview-col { display: flex; flex-direction: column; min-width: 0; }
  .preview-card { flex: 1; min-height: 0; }
  .view { flex: 1; min-height: 300px; overflow: hidden; background: #12161e; border-radius: 12px; }
  .hint {
    text-align: center; font-size: 11px; color: var(--text-muted);
    padding: 6px 0 2px;
  }

  @media (max-width: 900px) {
    .grid { grid-template-columns: 1fr; }
  }
</style>