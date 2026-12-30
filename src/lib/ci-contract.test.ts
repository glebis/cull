import { readdirSync, readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

const read = (path: string) => readFileSync(path, 'utf8');

describe('CI quality gate contract', () => {
  it('keeps native checks on Apple Silicon and queues bursts without displacing other PRs', () => {
    const ci = read('.github/workflows/ci.yml');
    const validate = read('.github/workflows/release-cull-validate.yml');
    const job = (workflow: string, id: string) =>
      workflow.split(`\n  ${id}:\n`)[1]?.split(/\n  [\w-]+:\n/)[0] ?? '';

    for (const [body, group] of [
      [job(ci, 'rust'), 'cull-macos-checks'],
      [job(validate, 'preflight'), "${{ github.event_name == 'pull_request' && 'cull-macos-checks' || 'cull-macos-validation' }}"],
      [job(ci, 'packaged-interaction-smoke'), 'cull-macos-smoke'],
    ]) {
      expect(body).toContain('runs-on: macos-15\n');
      expect(body).toContain('    concurrency:');
      expect(body).toContain(`      group: ${group}\n      queue: max`);
      expect(body).not.toContain('cancel-in-progress: true');
    }
    expect(job(ci, 'supply-chain')).toContain('runs-on: ubuntu-latest');
    for (const body of [job(ci, 'supply-chain'), job(validate, 'preflight')]) {
      expect(body).toContain('bash scripts/supply-chain-audit.sh check');
    }

    const publish = job(validate, 'publish-status');
    expect(publish).toContain('runs-on: ubuntu-latest');
    expect(publish).toContain('needs: preflight');
    expect(publish).toContain('if: always()');
    expect(publish).toContain('PREFLIGHT_RESULT: ${{ needs.preflight.result }}');
    expect(publish).not.toContain('needs.preflight.conclusion');
    for (const field of ['result', 'conclusion']) {
      expect(publish).toMatch(new RegExp(`"${field}": "%s".*\\$\\{PREFLIGHT_RESULT\\}`));
    }
  });

  it('retires macOS 14 while preserving ARM64 release and canary builds', () => {
    for (const file of readdirSync('.github/workflows').filter(name => /\.ya?ml$/.test(name))) {
      expect(read(`.github/workflows/${file}`)).not.toMatch(/\bmacos-14\b/);
    }
    for (const name of ['release', 'release-canary', 'update-tap']) {
      const workflow = read(`.github/workflows/${name}.yml`);
      const runners = [...workflow.matchAll(/^    runs-on: (.+)$/gm)].map(match => match[1]);
      expect(new Set(runners)).toEqual(new Set(['macos-15']));
      if (name !== 'update-tap') {
        expect(workflow).toContain('--target aarch64-apple-darwin --bundles app,dmg');
      }
    }
  });

  it('blocks ordinary merge CI on the packaged macOS interaction smoke and retains failure artifacts', () => {
    const ciWorkflow = read('.github/workflows/ci.yml');

    expect(ciWorkflow).toContain('packaged-interaction-smoke:');
    expect(ciWorkflow).toContain('bash tests/native/run-packaged-interaction-smoke.sh');
    expect(ciWorkflow).toContain('CULL_NATIVE_SMOKE_SHOTS: ${{ runner.temp }}/cull-native-interaction-smoke');
    const smoke = read('tests/native/run-packaged-interaction-smoke.sh');
    expect(smoke).toContain('CULL_NATIVE_INTERACTION_SMOKE=1');
    expect(smoke).toContain('python3 "$repo_root/tests/native/recovery-disconnect.py" "$app_binary"');
    expect(ciWorkflow).toContain('if: always()');
    expect(ciWorkflow).toContain('name: packaged-interaction-smoke-${{ github.run_id }}');
  });

  it('runs the production frontend build in every frontend CI tier', () => {
    const checkCi = read('scripts/check-ci.sh');
    const ciWorkflow = read('.github/workflows/ci.yml');
    const releaseWorkflow = read('.github/workflows/release.yml');
    const contributing = read('CONTRIBUTING.md');

    expect(checkCi).toMatch(/npm run check[\s\S]*npm test[\s\S]*npm run build/);
    expect(ciWorkflow).toContain('bash scripts/check-ci.sh frontend');
    expect(releaseWorkflow).toContain('npm run ci:frontend');
    expect(contributing).toContain(
      '`npm run ci:frontend` runs `npm ci`, `npm run check`, `npm test`, and `npm run build`.',
    );
  });

  it('keeps local helper worktrees out of Vitest discovery', () => {
    const viteConfig = read('vite.config.js');

    expect(viteConfig).toContain('configDefaults.exclude');
    expect(viteConfig).toContain('"**/.worktrees/**"');
  });

  it('keeps optimized Vite dependencies local to each worktree', () => {
    const viteConfig = read('vite.config.js');
    const gitignore = read('.gitignore');

    expect(viteConfig).toContain('const viteCacheVariant = nativeInteractionSmoke');
    expect(viteConfig).toContain('cacheDir: `.vite-cache/${viteCacheVariant}`');
    expect(gitignore).toContain('/.vite-cache/');
  });

  it('keeps the independently installed site package out of root Vitest discovery', () => {
    const viteConfig = read('vite.config.js');

    expect(viteConfig).toContain('"**/site/**"');
  });

  it('uses locked Rust dependencies and encodes Clippy warning policy in CI', () => {
    const checkCi = read('scripts/check-ci.sh');
    const releaseWorkflow = read('.github/workflows/release.yml');
    const contributing = read('CONTRIBUTING.md');

    expect(checkCi).toContain('cargo clippy --locked --all-targets');
    expect(checkCi).not.toContain('-D warnings');
    expect(checkCi).toContain('cargo test --locked --all-targets');
    expect(releaseWorkflow).toContain('npm run ci:rust');
    expect(contributing).toContain(
      '`npm run ci:rust` runs `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets`, and `cargo test --locked --all-targets`. Clippy warnings are reported but not denied until `imageview-2w6.11` cleans up the existing warning backlog.',
    );
  });
});
