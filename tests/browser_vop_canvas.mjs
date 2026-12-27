// Live browser test for the VOP canvas: loads a real scene in the web build,
// gives the canvas focus, presses real keyboard keys through Playwright and
// compares screenshots of the canvas region.
//
// Run:
//   STREAM_URL=http://127.0.0.1:8123/ PLAYWRIGHT_MODULE=/path/to/playwright/index.mjs \
//     node tests/browser_vop_canvas.mjs
//
// Optional: BROWSER_SHOT_DIR=/tmp/vop-shots saves every screenshot.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';

const playwrightModule = process.env.PLAYWRIGHT_MODULE || 'playwright';
const { chromium } = await import(playwrightModule);
const url = process.env.STREAM_URL || 'http://127.0.0.1:8123/';
const shotDir = process.env.BROWSER_SHOT_DIR || '';
if (shotDir) fs.mkdirSync(shotDir, { recursive: true });

const GRAPH_RECT = { x: 780, y: 292, w: 640, h: 228 };
const VIEWPORT = { width: 1440, height: 900 };

function decodePng(buffer) {
  if (buffer.readUInt32BE(0) !== 0x89504e47) throw new Error('not a PNG');
  let offset = 8;
  let width = 0;
  let height = 0;
  let bitDepth = 0;
  let colorType = 0;
  let interlace = 0;
  const idat = [];
  while (offset < buffer.length) {
    const length = buffer.readUInt32BE(offset);
    const type = buffer.toString('ascii', offset + 4, offset + 8);
    const data = buffer.subarray(offset + 8, offset + 8 + length);
    if (type === 'IHDR') {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      bitDepth = data[8];
      colorType = data[9];
      interlace = data[12];
    } else if (type === 'IDAT') {
      idat.push(data);
    } else if (type === 'IEND') {
      break;
    }
    offset += 12 + length;
  }
  if (bitDepth !== 8 || interlace !== 0) throw new Error(`unsupported PNG ${bitDepth}/${interlace}`);
  const channels = colorType === 6 ? 4 : colorType === 2 ? 3 : 0;
  if (!channels) throw new Error(`unsupported PNG color type ${colorType}`);
  const raw = zlib.inflateSync(Buffer.concat(idat));
  const stride = width * channels;
  const out = Buffer.alloc(stride * height);
  let pos = 0;
  for (let y = 0; y < height; y++) {
    const filter = raw[pos++];
    const row = y * stride;
    const prev = row - stride;
    for (let x = 0; x < stride; x++) {
      const value = raw[pos++];
      const a = x >= channels ? out[row + x - channels] : 0;
      const b = y > 0 ? out[prev + x] : 0;
      const c = x >= channels && y > 0 ? out[prev + x - channels] : 0;
      let decoded = value;
      if (filter === 1) decoded = value + a;
      else if (filter === 2) decoded = value + b;
      else if (filter === 3) decoded = value + ((a + b) >> 1);
      else if (filter === 4) {
        const p = a + b - c;
        const pa = Math.abs(p - a);
        const pb = Math.abs(p - b);
        const pc = Math.abs(p - c);
        decoded = value + (pa <= pb && pa <= pc ? a : pb <= pc ? b : c);
      } else if (filter !== 0) {
        throw new Error(`unsupported PNG filter ${filter}`);
      }
      out[row + x] = decoded & 0xff;
    }
  }
  return { width, height, channels, data: out };
}

// Fraction of pixels in the canvas region whose strongest channel changed.
function changedFraction(a, b) {
  const left = decodePng(a);
  const right = decodePng(b);
  if (left.width !== right.width || left.height !== right.height) return 1;
  let changed = 0;
  let total = 0;
  for (let y = GRAPH_RECT.y; y < GRAPH_RECT.y + GRAPH_RECT.h; y++) {
    for (let x = GRAPH_RECT.x; x < GRAPH_RECT.x + GRAPH_RECT.w; x++) {
      const li = (y * left.width + x) * left.channels;
      const ri = (y * right.width + x) * right.channels;
      const delta = Math.max(
        Math.abs(left.data[li] - right.data[ri]),
        Math.abs(left.data[li + 1] - right.data[ri + 1]),
        Math.abs(left.data[li + 2] - right.data[ri + 2]),
      );
      if (delta > 24) changed++;
      total++;
    }
  }
  return changed / total;
}

const failures = [];
const checks = [];
function expectChanged(label, a, b, min = 0.0008) {
  const fraction = changedFraction(a, b);
  checks.push(`${label}: changed ${(fraction * 100).toFixed(2)}%`);
  if (fraction < min) failures.push(`${label} did not change the canvas (${(fraction * 100).toFixed(3)}%)`);
}
function expectSame(label, a, b, max = 0.0015) {
  const fraction = changedFraction(a, b);
  checks.push(`${label}: diff ${(fraction * 100).toFixed(3)}%`);
  if (fraction > max) failures.push(`${label} changed the canvas (${(fraction * 100).toFixed(3)}%)`);
}

const browser = await chromium.launch({
  headless: true,
  args: [
    '--no-sandbox',
    '--use-gl=angle',
    '--use-angle=swiftshader',
    '--enable-unsafe-swiftshader',
    '--enable-webgl',
    '--ignore-gpu-blocklist',
    '--disable-dev-shm-usage',
  ],
});
const page = await browser.newPage({ viewport: VIEWPORT });
const consoleErrors = [];
page.on('console', (message) => {
  if (message.type() === 'error') consoleErrors.push(message.text());
});
page.on('pageerror', (error) => consoleErrors.push(`pageerror: ${error}`));

const scene = {
  app: 'stream',
  version: 2,
  nodes: [
    {
      title: 'grid',
      kind: 'Grid',
      params: [{ Vec3: [14.0, 0.0, 14.0] }, { Int: 10 }],
      pos: [0.0, 0.0],
    },
    {
      title: 'look',
      kind: 'VopNetwork',
      params: [
        { Text: 'look' },
        { Text: 'amount' },
        { Enum: 0 },
        {
          Text: JSON.stringify({
            nodes: [
              { id: 1, kind: 'Global', inputs: [], values: [0.0], text: ['P'], pos: [0.0, 0.0], name: 'P' },
              { id: 2, kind: 'Noise', inputs: [1], values: [3.0, 1.0, 0.0, 0.0, 0.0], text: [], pos: [190.0, 10.0], name: 'Noise' },
              {
                id: 3,
                kind: 'Ramp',
                inputs: [2],
                values: [0.0, 0.33, 0.66, 1.0, 0.02, 0.02, 0.05, 0.15, 0.3, 0.75, 0.95, 0.45, 0.12, 1.0, 1.0, 1.0],
                text: [],
                pos: [380.0, 20.0],
                name: 'Ramp',
              },
              { id: 4, kind: 'Output', inputs: [3], values: [], text: ['Cd'], pos: [570.0, 10.0], name: 'Colour' },
              { id: 5, kind: 'Noise', inputs: [1], values: [5.0, 1.0, 0.0, 0.0, 0.0], text: [], pos: [190.0, 150.0], name: 'Density' },
              { id: 6, kind: 'Output', inputs: [5], values: [], text: ['f@density'], pos: [570.0, 150.0], name: 'Density Out' },
            ],
            outputs: [],
          }),
        },
      ],
      pos: [250.0, 0.0],
    },
  ],
  edges: [{ from: 0, to: 1, slot: 0 }],
  display: 1,
  active_camera: null,
  playback: { start: 1.0, end: 120.0, fps: 24.0, frame: 24.0 },
};
const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'stream-vop-browser-'));
const scenePath = path.join(tempDir, 'scene.json');
fs.writeFileSync(scenePath, JSON.stringify(scene));

const wait = (ms) => page.waitForTimeout(ms);
const shot = async (name) => {
  await wait(550);
  const buffer = await page.screenshot();
  if (shotDir) fs.writeFileSync(path.join(shotDir, `${name}.png`), buffer);
  return buffer;
};
const drag = async (x1, y1, x2, y2, steps = 14, release = true) => {
  await page.mouse.move(x1, y1);
  await wait(120);
  await page.mouse.down();
  await wait(100);
  for (let i = 1; i <= steps; i++) {
    await page.mouse.move(x1 + ((x2 - x1) * i) / steps, y1 + ((y2 - y1) * i) / steps);
    await wait(25);
  }
  if (release) {
    await page.mouse.up();
    await wait(450);
  }
};

try {
  await page.goto(url, { waitUntil: 'load', timeout: 120000 });
  await wait(9000);
  await page.locator('canvas').first().click({ position: { x: 400, y: 320 } });
  await wait(600);

  // Open the scene through the real Ctrl+O file picker.
  let inputs = await page.locator('input').count();
  for (let attempt = 0; attempt < 40 && inputs < 2; attempt++) {
    await page.keyboard.press('Control+O');
    await wait(450);
    inputs = await page.locator('input').count();
  }
  if (inputs < 2) throw new Error('Ctrl+O did not open the scene file picker');
  await page.locator('input').last().setInputFiles(scenePath);
  await wait(3000);

  // Open the VOP Network pane and give it room beside the viewport.
  await page.mouse.click(760, 663);
  await wait(1200);
  await page.mouse.click(1438, 489);
  await wait(900);
  await page.mouse.click(1215, 395);
  await wait(1500);
  await drag(1140, 300, 760, 300, 14, true);
  await page.mouse.click(852, 105);
  await wait(1200);

  // Click the VOP canvas once to focus it, then move the pointer off the pane.
  await page.mouse.click(1400, 500);
  await wait(500);
  await page.mouse.move(300, 300);
  await wait(400);

  const ready = await shot('01-ready');

  // Ctrl+A selects all nodes; Delete removes them; Ctrl+Z restores them.
  await page.keyboard.press('Control+a');
  const selectedAll = await shot('02-ctrl-a');
  expectChanged('Ctrl+A selects all nodes', ready, selectedAll);
  await page.keyboard.press('Delete');
  const deleted = await shot('03-delete');
  expectChanged('Delete removes the selection', selectedAll, deleted, 0.01);
  await page.keyboard.press('Control+z');
  const undoDelete = await shot('04-undo-delete');
  expectSame('Ctrl+Z restores the deleted nodes and selection', selectedAll, undoDelete);
  await page.keyboard.press('Control+Shift+z');
  const redoShiftZ = await shot('05-redo-shift-z');
  expectSame('Ctrl+Shift+Z redoes the delete', deleted, redoShiftZ);
  await page.keyboard.press('Control+z');
  await wait(400);
  await page.keyboard.press('Control+y');
  const redoY = await shot('06-redo-y');
  expectSame('Ctrl+Y redoes the delete', deleted, redoY);
  await page.keyboard.press('Control+z');
  await wait(450);

  // Select the Density node, copy it, paste it, then duplicate it.
  await page.mouse.click(1003, 462);
  await page.mouse.move(300, 300);
  await wait(500);
  const beforeCopy = await shot('07-density-selected');
  await page.keyboard.press('Control+c');
  await wait(300);
  await page.keyboard.press('Control+v');
  const pasted = await shot('08-ctrl-v-paste');
  expectChanged('Ctrl+C and Ctrl+V paste a copy', beforeCopy, pasted, 0.004);
  await page.keyboard.press('Control+z');
  await wait(500);
  const undoPaste = await shot('09-undo-paste');
  expectSame('Ctrl+Z undoes the paste', beforeCopy, undoPaste);
  await page.keyboard.press('Control+d');
  const duplicated = await shot('10-ctrl-d-duplicate');
  expectChanged('Ctrl+D duplicates the selected node', beforeCopy, duplicated, 0.004);
  await page.keyboard.press('Control+z');
  await wait(500);

  // Drag Noise near Ramp: hold the button down to catch the alignment guides,
  // release to commit the snapped move, then undo it.
  await page.mouse.click(1003, 345);
  await page.mouse.move(300, 300);
  await wait(500);
  const beforeDrag = await shot('11-noise-selected');
  await drag(1008, 338, 1042, 347, 14, false);
  await wait(500);
  const duringDrag = await page.screenshot();
  if (shotDir) fs.writeFileSync(path.join(shotDir, '12-drag-guides.png'), duringDrag);
  await page.mouse.up();
  await page.mouse.move(300, 300);
  await wait(500);
  const afterDrag = await shot('13-drag-snapped');
  expectChanged('dragging Noise near Ramp moves the node and shows guides', beforeDrag, duringDrag, 0.004);
  expectChanged('alignment guides clear when the drag is released', duringDrag, afterDrag, 0.0002);
  expectChanged('releasing a snapped drag moves the node', beforeDrag, afterDrag, 0.001);
  await page.keyboard.press('Control+z');
  await wait(500);
  const undoDrag = await shot('14-undo-drag');
  expectSame('Ctrl+Z restores the node after a drag', beforeDrag, undoDrag);

  // Shift+drag a marquee around Density and Density Out to add them to Noise.
  await page.keyboard.down('Shift');
  await page.mouse.move(900, 420);
  await wait(120);
  await page.mouse.down();
  await wait(100);
  for (let i = 1; i <= 14; i++) {
    await page.mouse.move(900 + (525 * i) / 14, 420 + (125 * i) / 14);
    await wait(30);
  }
  await page.mouse.up();
  await page.keyboard.up('Shift');
  await page.mouse.move(300, 300);
  await wait(500);
  const marquee = await shot('15-shift-marquee');
  expectChanged('Shift+drag marquee adds nodes to the selection', undoDrag, marquee, 0.0008);

  // F frames the selection; Home fits the whole graph again.
  await page.keyboard.press('f');
  const framed = await shot('16-f-frame');
  expectChanged('F frames the selected nodes', marquee, framed, 0.01);
  await page.keyboard.press('Home');
  const fitted = await shot('17-home-fit');
  expectChanged('Home fits all nodes again', framed, fitted, 0.01);

  // Backspace removes the selected nodes and undo brings them back.
  await page.mouse.click(900, 440);
  await page.mouse.move(300, 300);
  await wait(450);
  const beforeBackspace = await shot('18-before-backspace');
  await page.keyboard.press('Backspace');
  const backspaced = await shot('19-backspace');
  expectChanged('Backspace removes the selected nodes', beforeBackspace, backspaced, 0.004);
  await page.keyboard.press('Control+z');
  await wait(450);
  const afterBackspaceUndo = await shot('20-undo-backspace');
  expectSame('Ctrl+Z restores nodes removed with Backspace', beforeBackspace, afterBackspaceUndo);

  // Escape releases canvas focus: Ctrl+A no longer changes the canvas.
  await page.keyboard.press('Escape');
  await wait(300);
  const escaped = await shot('21-escape-releases-focus');
  await page.keyboard.press('Control+a');
  const afterEscapedCtrlA = await shot('22-ctrl-a-after-escape');
  expectSame('Escape releases canvas focus for Ctrl+A', escaped, afterEscapedCtrlA);
} catch (error) {
  failures.push(`exception: ${error && error.stack ? error.stack : error}`);
} finally {
  await browser.close();
  fs.rmSync(tempDir, { recursive: true, force: true });
}

for (const line of checks) console.log(`ok - ${line}`);
const relevantErrors = consoleErrors.filter((text) => !text.includes('favicon'));
if (relevantErrors.length) failures.push(`console errors: ${relevantErrors.join(' | ')}`);
if (failures.length) {
  for (const failure of failures) console.error(`FAIL - ${failure}`);
  process.exit(1);
}
console.log('All VOP canvas browser checks passed.');
