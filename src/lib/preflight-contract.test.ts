import { describe, expect, it } from 'vitest';
import { existsSync, readFileSync, mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';

const root = process.cwd();
const scriptPath = join(root, 'scripts/preflight.sh');
const packageJson = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));

describe('Cull preflight command', () => {
    it('exposes a package script for tiered project preflight checks', () => {
        expect(packageJson.scripts.preflight).toBe('bash scripts/preflight.sh');
    });

    it('provides hook, quick, full, and release tiers for the real Cull checks', () => {
        expect(existsSync(scriptPath)).toBe(true);

        const source = readFileSync(scriptPath, 'utf8');
        expect(source).toMatch(/^#!\/usr\/bin\/env bash/);
        expect(source).toContain('hook)');
        expect(source).toContain('quick)');
        expect(source).toContain('full)');
        expect(source).toContain('release)');
        expect(source).toContain('tauri-mock');
        expect(source).toContain('npm run check');
        expect(source).toContain('npm test');
        expect(source).toContain('cargo fmt --all -- --check');
        expect(source).toContain('cargo clippy --all-targets');
        expect(source).toContain('cargo test --all-targets');
        expect(source).toContain('npm run audit:licenses');
        expect(source).toContain('npm run build');
        expect(source).not.toMatch(/\bgo test\b/);
        expect(source).not.toContain('golangci-lint');
        expect(source).not.toContain('gofmt');
        expect(source).not.toContain('default.nix');
        expect(source).not.toContain('go.sum');
    });

    it.each([
        {scanExit: 1, expected: 0, message: ''},
        {scanExit: 0, expected: 1, message: 'app source must not import tauri-mock'},
        {scanExit: 2, expected: 2, message: 'ripgrep mock-import scan exited 2'},
        {scanExit: 127, expected: 127, message: 'ripgrep mock-import scan exited 127'},
    ])('fails closed if the actual mock-import scan exits $scanExit', ({scanExit,expected,message}) => {
        const fixture = mkdtempSync(join(tmpdir(), 'cull-rg-preflight-'));
        try {
            writeFileSync(join(fixture, 'rg'), '#!/bin/sh\nexit '+scanExit+'\n', {mode:0o755});
            const result = spawnSync('bash',[scriptPath,'hook'],{
                cwd:root,encoding:'utf8',env:{...process.env,CULL_PREFLIGHT_DRY_RUN:'0',
                    PATH:fixture+':'+process.env.PATH}
            });
            expect(result.error).toBeUndefined();
            expect(result.status).toBe(expected);
            if(message) expect(result.stderr).toContain(message);
        } finally {
            rmSync(fixture,{recursive:true,force:true});
        }
    });

    it('documents npm preflight as the replacement for generic bd preflight', () => {
        const contributing = readFileSync(join(root, 'CONTRIBUTING.md'), 'utf8');
        const agents = readFileSync(join(root, 'AGENTS.md'), 'utf8');

        expect(contributing).toContain('npm run preflight -- quick');
        expect(contributing).toContain('npm run preflight -- full');
        expect(contributing).toContain('npm run preflight -- release');
        expect(agents).toContain('Do not use `bd preflight --check`');
        expect(agents).toContain('embedded bd preflight cannot be configured');
        expect(agents).toContain('npm run preflight -- <hook|quick|full|release>');
    });
});
