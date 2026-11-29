import { build, context } from 'esbuild';
import { mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { basename, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = dirname(fileURLToPath(import.meta.url));
const dist = resolve(root, 'dist');
const assets = resolve(dist, 'assets');
const watch = process.argv.includes('--watch');

const favicon = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">
  <rect width="32" height="32" rx="4" fill="#e8e4da"/>
  <g fill="#17191a">
    <circle cx="9" cy="9" r="2"/><circle cx="16" cy="9" r="2"/><circle cx="23" cy="9" r="2"/>
    <circle cx="9" cy="16" r="2"/><circle cx="23" cy="16" r="2"/>
    <circle cx="9" cy="23" r="2"/><circle cx="16" cy="23" r="2"/><circle cx="23" cy="23" r="2"/>
  </g>
  <path d="M16 9v7l7 7" fill="none" stroke="#a3562f" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
  <circle cx="16" cy="16" r="2.6" fill="#a3562f"/>
</svg>`;

const options = {
  absWorkingDir: root,
  entryPoints: [resolve(root, 'src/main.js')],
  bundle: true,
  minify: !watch,
  sourcemap: false,
  format: 'esm',
  target: ['es2020'],
  outdir: assets,
  entryNames: '[name]-[hash]',
  assetNames: '[name]-[hash]',
  loader: { '.woff2': 'file', '.svg': 'file' },
  metafile: true,
  logLevel: 'info',
  write: true,
};

async function finalize(metafile) {
  if (!metafile) return;
  const outputs = Object.keys(metafile.outputs);
  const js = outputs.find((output) => output.endsWith('.js'));
  if (!js) throw new Error('esbuild produced no JavaScript output');
  const css = outputs.find((output) => output.endsWith('.css'));

  const template = await readFile(resolve(root, 'index.html'), 'utf8');
  const cssTag = css
    ? `    <link rel="stylesheet" href="/ui/assets/${basename(css)}" />`
    : '';
  const jsTag = `    <script type="module" src="/ui/assets/${basename(js)}"></script>`;
  const html = template.replace('    <!--CSS-->', cssTag).replace('    <!--JS-->', jsTag);
  await writeFile(resolve(dist, 'index.html'), html);
  await writeFile(resolve(assets, 'favicon.svg'), favicon);
}

await rm(dist, { recursive: true, force: true });
await mkdir(assets, { recursive: true });

if (watch) {
  const plugin = {
    name: 'respondi-html',
    setup(build) {
      build.onEnd(async (result) => {
        await finalize(result.metafile);
      });
    },
  };
  const ctx = await context({ ...options, plugins: [plugin] });
  await ctx.watch();
  console.log('respondi ui: watching src/');
} else {
  const result = await build(options);
  await finalize(result.metafile);
}
