import { describe, expect, it } from 'vitest';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';

const root = process.cwd();
const scriptPath = join(root, 'scripts/preflight.sh');

describe('preflight mock-import scan failure semantics', () => {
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

});
