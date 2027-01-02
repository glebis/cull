import { describe, expect, it } from 'vitest';
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

const root = process.cwd();

function walk(dir: string): string[] {
    if (!existsSync(dir)) return [];
    return readdirSync(dir).flatMap((entry) => {
        const path = join(dir, entry);
        if (entry === 'node_modules' || entry === 'target' || entry === '.svelte-kit') return [];
        if (statSync(path).isDirectory()) return walk(path);
        return path;
    });
}

function frontendInvokeNames(): string[] {
    const files = walk(join(root, 'src')).filter((file) => {
        if (!/\.(ts|svelte)$/.test(file)) return false;
        if (/\.test\.ts$/.test(file)) return false;
        if (file.endsWith('tauri-mock.ts')) return false;
        return true;
    });

    const names = new Set<string>();
    const invokeRe = /invoke(?:<[^>]+>)?\(\s*['"]([a-zA-Z0-9_]+)['"]/g;

    for (const file of files) {
        const source = readFileSync(file, 'utf8');
        for (const match of source.matchAll(invokeRe)) {
            names.add(match[1]);
        }
    }

    return [...names].sort();
}

function apiInvokeNames(): string[] {
    const source = readFileSync(join(root, 'src/lib/api.ts'), 'utf8');
    const names = new Set<string>();
    const invokeRe = /invoke(?:<[^>]+>)?\(\s*['"]([a-zA-Z0-9_]+)['"]/g;

    for (const match of source.matchAll(invokeRe)) {
        names.add(match[1]);
    }

    return [...names].sort();
}

const REGISTERED_COMMANDS_WITHOUT_API_WRAPPER = [
    'apply_export_patches',
    'approve_catalog_values',
    'assemble_export_pdf',
    'attach_images_to_catalog_work',
    'choose_file_export_folder',
    'create_catalog_field_def',
    'create_catalog_preset',
    'create_catalog_work',
    'create_export_manifest',
    'deprecate_catalog_field_def',
    'develop_export',
    'develop_master',
    'develop_source',
    'finish_picks_quit',
    'get_catalog_preset',
    'get_catalog_record',
    'get_catalog_suggestion_job',
    'get_export_asset',
    'latest_file_export_receipt',
    'list_catalog_drafts',
    'list_catalog_fields',
    'list_catalog_presets',
    'list_catalog_values',
    'list_export_presets',
    'list_session_events',
    'load_installed_plugins',
    'plugin_invoke',
    'preview_file_export',
    'reject_catalog_values',
    'retry_file_export',
    'reveal_file_export',
    'run_file_export_next',
    'save_export_image',
    'set_catalog_draft_value',
    'set_catalog_draft_values',
    'set_picks_unsaved',
    'suggest_catalog_values',
    'update_catalog_preset',
    'validate_export_manifest',
];

function invokeHandlerSource(): string {
    const source = readFileSync(join(root, 'src-tauri/src/lib.rs'), 'utf8');
    const startToken = '.invoke_handler(tauri::generate_handler![';
    const start = source.indexOf(startToken);
    if (start === -1) throw new Error('Could not find Tauri invoke handler');
    const end = source.indexOf('])', start);
    if (end === -1) throw new Error('Could not find Tauri invoke handler end');
    return source.slice(start + startToken.length, end);
}

function registeredCommandNames(): string[] {
    // Commands live in several Rust modules. Check every entry so a new
    // module or an unfamiliar registration cannot silently bypass the audit.
    const names = new Set<string>();
    const source = invokeHandlerSource().replace(/\/\/.*$/gm, '');
    for (const entry of source.split(',').map(path => path.trim()).filter(Boolean)) {
        const match = /^(?:\w+::)*(\w+)$/.exec(entry);
        if (!match) throw new Error(`Unrecognized Tauri command registration: ${entry}`);
        names.add(match[1]);
    }

    return [...names].sort();
}

function appPermissionCommands(): Map<string, string[]> {
    const permissions = new Map<string, string[]>();
    const files = walk(join(root, 'src-tauri/permissions')).filter((file) => file.endsWith('.toml'));

    for (const file of files) {
        const source = readFileSync(file, 'utf8');
        const blocks = source
            .split(/\n(?=\[\[permission\]\])/)
            .filter((block) => block.includes('[[permission]]'));

        for (const block of blocks) {
            const id = block.match(/identifier\s*=\s*"([^"]+)"/)?.[1];
            const allowBody = block.match(/commands\.allow\s*=\s*\[([\s\S]*?)\]/)?.[1];
            if (!id || !allowBody) continue;
            const commands = [...allowBody.matchAll(/"([a-zA-Z0-9_]+)"/g)].map((match) => match[1]).sort();
            permissions.set(id, commands);
        }
    }

    return permissions;
}

type Capability = {
    identifier: string;
    windows?: string[];
    permissions: Array<string | { identifier: string }>;
};

function capabilityFiles(): Capability[] {
    const files = walk(join(root, 'src-tauri/capabilities')).filter((file) => file.endsWith('.json'));
    return files.flatMap((file) => {
        const parsed = JSON.parse(readFileSync(file, 'utf8'));
        if (Array.isArray(parsed)) return parsed;
        if (Array.isArray(parsed.capabilities)) return parsed.capabilities;
        return [parsed];
    });
}

function activeAppPermissionIds(): string[] {
    const ids = new Set<string>();

    for (const capability of capabilityFiles()) {
        for (const permission of capability.permissions ?? []) {
            const id = typeof permission === 'string' ? permission : permission.identifier;
            if (!id.includes(':')) ids.add(id);
        }
    }

    return [...ids].sort();
}

function activeAppCommandPermissions(): Map<string, string[]> {
    const definitions = appPermissionCommands();
    const activeIds = activeAppPermissionIds();
    const commands = new Map<string, string[]>();

    for (const id of activeIds) {
        for (const command of definitions.get(id) ?? []) {
            const ids = commands.get(command) ?? [];
            ids.push(id);
            commands.set(command, ids);
        }
    }

    return commands;
}

describe('Tauri command contract', () => {
    it('registers every frontend invoke command', () => {
        const registered = new Set(registeredCommandNames());
        const missing = frontendInvokeNames().filter((name) => !registered.has(name));

        expect(missing).toEqual([]);
    });

    it('tracks registered commands that do not yet have api.ts wrappers', () => {
        const apiCommands = new Set(apiInvokeNames());
        const missing = registeredCommandNames().filter((name) => !apiCommands.has(name));

        expect(missing).toEqual(REGISTERED_COMMANDS_WITHOUT_API_WRAPPER);
    });

    it('grants every registered app command through an active capability permission', () => {
        const registered = registeredCommandNames();
        const activePermissions = new Set(activeAppPermissionIds());
        const definedPermissions = appPermissionCommands();
        const commandPermissions = activeAppCommandPermissions();

        const unknownPermissions = [...activePermissions].filter((id) => !definedPermissions.has(id));
        const missing = registered.filter((command) => !commandPermissions.has(command));
        const extra = [...commandPermissions.keys()].filter((command) => !registered.includes(command));
        const duplicates = [...commandPermissions.entries()]
            .filter(([, ids]) => ids.length > 1)
            .map(([command, ids]) => `${command}: ${ids.join(', ')}`);

        expect(unknownPermissions).toEqual([]);
        expect(missing).toEqual([]);
        expect(extra).toEqual([]);
        expect(duplicates).toEqual([]);
    });

    it('splits high-risk commands into dedicated app capability groups', () => {
        const commandPermissions = activeAppCommandPermissions();

        expect(commandPermissions.get('finish_picks_quit')).toEqual(['app-ui']);
        expect(commandPermissions.get('set_picks_unsaved')).toEqual(['app-ui']);
        expect(commandPermissions.get('delete_images_permanently')).toEqual(['app-file-access']);
        expect(commandPermissions.get('set_api_key')).toEqual(['app-ai-processing']);
        expect(commandPermissions.get('assemble_export_pdf')).toEqual(['app-export-publishing']);
        expect(commandPermissions.get('choose_file_export_folder')).toEqual(['app-file-export']);
        expect(commandPermissions.get('run_file_export_next')).toEqual(['app-file-export']);
        expect(commandPermissions.get('create_mcp_token')).toEqual(['app-admin']);
        expect(commandPermissions.get('start_dictation')).toEqual(['app-ui']);
        expect(commandPermissions.get('set_rating')).toEqual(['app-curation']);
        expect(commandPermissions.get('get_clipboard_monitor_status')).toEqual(['app-read']);
        expect(commandPermissions.get('start_clipboard_monitor')).toEqual(['app-file-access']);
        expect(commandPermissions.get('stop_clipboard_monitor')).toEqual(['app-file-access']);
        expect(commandPermissions.get('set_clipboard_monitor_capture_existing_on_start')).toEqual(['app-file-access']);
        expect(commandPermissions.get('set_clipboard_monitor_capture_dir')).toEqual(['app-file-access']);
        expect(commandPermissions.get('move_clipboard_capture_folder')).toEqual(['app-file-access']);
        expect(commandPermissions.get('publish_clipboard_collection')).toEqual(['app-export-publishing']);
    });

    it('exposes Preview Display state commands through the UI capability', () => {
        const registered = new Set(registeredCommandNames());
        const commandPermissions = activeAppCommandPermissions();

        expect(registered.has('get_preview_state')).toBe(true);
        expect(registered.has('update_preview_state')).toBe(true);
        expect(commandPermissions.get('get_preview_state')).toEqual(['app-ui']);
        expect(commandPermissions.get('update_preview_state')).toEqual(['app-ui']);
    });

    it('targets app command capabilities only at first-party app windows', () => {
        const appCapabilities = capabilityFiles().filter((capability) => capability.identifier.startsWith('app-'));

        expect(appCapabilities.map((capability) => capability.identifier).sort()).toEqual([
            'app-admin',
            'app-ai-processing',
            'app-curation',
            'app-export-publishing',
            'app-file-access',
            'app-file-export',
            'app-photos',
            'app-read',
            'app-ui',
        ]);

        for (const capability of appCapabilities) {
            expect(capability.windows).toEqual(
                capability.identifier === 'app-photos' ? ['main'] : ['main', 'window-*'],
            );
        }
    });

    it('allows the native Tauri header drag command used by data-tauri-drag-region', () => {
        const defaultCapability = capabilityFiles().find((capability) => capability.identifier === 'default');
        const permissions = defaultCapability?.permissions.map((permission) =>
            typeof permission === 'string' ? permission : permission.identifier
        );

        expect(permissions).toContain('core:window:allow-start-dragging');
    });

    it('allows opening generated local files from share results', () => {
        const defaultCapability = capabilityFiles().find((capability) => capability.identifier === 'default');
        const openPathPermission = defaultCapability?.permissions.find((permission) =>
            typeof permission !== 'string' && permission.identifier === 'opener:allow-open-path'
        );

        expect(openPathPermission).toEqual({
            identifier: 'opener:allow-open-path',
            allow: [
                { path: '$HOME/**/*' },
                { path: '$APPDATA/**/*' },
            ],
        });
    });
});
