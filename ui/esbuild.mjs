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

const base = {
  absWorkingDir: root,
  bundle: true,
  minify: !watch,
  sourcemap: false,
  target: ['es2020'],
  outdir: assets,
  entryNames: '[name]-[hash]',
  assetNames: '[name]-[hash]',
  loader: { '.woff2': 'file', '.svg': 'file' },
  metafile: true,
  logLevel: 'info',
  write: true,
};

const mainOptions = {
  ...base,
  entryPoints: [resolve(root, 'src/main.js')],
  format: 'esm',
};

// The no-flash bootstrap must run synchronously in <head>, so it is an IIFE
// classic script rather than a deferred ES module.
const themeOptions = {
  ...base,
  entryPoints: [resolve(root, 'src/theme.js')],
  format: 'iife',
  entryNames: 'theme-[hash]',
};

let mainMetafile = null;
let themeMetafile = null;
let finalizeChain = Promise.resolve();

function javascript(outputs) {
  return outputs.find((output) => output.endsWith('.js'));
}

async function finalize() {
  if (!mainMetafile) return;
  const js = javascript(Object.keys(mainMetafile.outputs));
  if (!js) throw new Error('esbuild produced no JavaScript output');
  const css = Object.keys(mainMetafile.outputs).find((output) =>
    output.endsWith('.css'),
  );
  const theme = themeMetafile
    ? javascript(Object.keys(themeMetafile.outputs))
    : null;

  const template = await readFile(resolve(root, 'index.html'), 'utf8');
  const themeTag = theme
    ? `    <script src="/ui/assets/${basename(theme)}"></script>`
    : '';
  const cssTag = css
    ? `    <link rel="stylesheet" href="/ui/assets/${basename(css)}" />`
    : '';
  const jsTag = `    <script type="module" src="/ui/assets/${basename(js)}"></script>`;
  const html = template
    .replace('    <!--THEME-->', themeTag)
    .replace('    <!--CSS-->', cssTag)
    .replace('    <!--JS-->', jsTag);
  await writeFile(resolve(dist, 'index.html'), html);
  await writeFile(resolve(assets, 'favicon.svg'), favicon);
}

function scheduleFinalize() {
  finalizeChain = finalizeChain.then(finalize).catch((error) => {
    console.error(error);
  });
  return finalizeChain;
}

await rm(dist, { recursive: true, force: true });
await mkdir(assets, { recursive: true });

if (watch) {
  const mainPlugin = {
    name: 'respondi-html',
    setup(build) {
      build.onEnd((result) => {
        mainMetafile = result.metafile ?? mainMetafile;
        return scheduleFinalize();
      });
    },
  };
  const themePlugin = {
    name: 'respondi-theme-html',
    setup(build) {
      build.onEnd((result) => {
        themeMetafile = result.metafile ?? themeMetafile;
        return scheduleFinalize();
      });
    },
  };
  const mainCtx = await context({ ...mainOptions, plugins: [mainPlugin] });
  const themeCtx = await context({ ...themeOptions, plugins: [themePlugin] });
  await Promise.all([mainCtx.watch(), themeCtx.watch()]);
  console.log('respondi ui: watching src/');
} else {
  const [mainResult, themeResult] = await Promise.all([
    build(mainOptions),
    build(themeOptions),
  ]);
  mainMetafile = mainResult.metafile;
  themeMetafile = themeResult.metafile;
  await finalize();
}
