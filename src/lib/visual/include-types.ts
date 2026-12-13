
/**
 * Контракты Frontend для Rust Pawn Workspace Include Index.
 *
 * Структура соответствует PawnWorkspaceSymbolDto
 * и PawnWorkspaceParameterDto из commands/pawn.rs.
 */

export type PawnIncludePosition = {
    line: number;
    character: number;
};

export type PawnIncludeRange = {
    start: PawnIncludePosition;
    end: PawnIncludePosition;
};

export type PawnIncludeParameter = {
    name: string;

    type_hint: string;

    tag: string | null;

    dimensions: number;

    is_ref: boolean;

    is_const: boolean;

    is_variadic: boolean;

    has_default: boolean;
};

/**
 * Контракт постраничного ответа Rust Include Index.
 *
 * Имена полей совпадают с Serialize DTO в Rust.
 */
export type PawnWorkspaceIncludeSymbolsPage = {
    items: PawnWorkspaceIncludeSymbol[];

    offset: number;

    limit: number;

    total: number;

    has_more: boolean;
};

export type PawnWorkspaceIncludeSymbol = {
    name: string;

    uri: string;

    kind: string;

    detail: string | null;

    range: PawnIncludeRange;

    selection_range: PawnIncludeRange;

    is_external: boolean;

    tag: string | null;

    dimensions: number;

    return_type: string;

    params: PawnIncludeParameter[];

    is_definition: boolean;
};

/**
 * Извлекает Pawn SymbolKind из WorkspaceSymbolKind.
 */
export function getIncludeSymbolKind(kind: string): string {
    const match = /^Pawn\((.+)\)$/.exec(kind);

    return match?.[1] ?? kind;
}

/**
 * Проверяет расширение .inc.
 *
 * Не проверяем is_external:
 * самостоятельный .inc проекта тоже должен отображаться
 * в Includes Browser.
 */
export function isPawnIncludeSymbol(
    symbol: PawnWorkspaceIncludeSymbol
): boolean {
    return /\.inc(?:$|[?#])/i.test(symbol.uri);
}

/**
 * Преобразует file URI в отображаемый путь.
 */
export function includeUriToPath(uri: string): string {
    try {
        if (uri.startsWith('file:')) {
            const url = new URL(uri);

            let path = decodeURIComponent(url.pathname);

            // Windows file URI: /C:/Projects/...
            if (/^\/[a-zA-Z]:\//.test(path)) {
                path = path.slice(1);
            }

            return path.replace(/\//g, '\\');
        }

        return decodeURIComponent(uri);
    } catch {
        return uri;
    }
}

/**
 * Возвращает имя файла без полного пути.
 */
export function includeUriToName(uri: string): string {
    const path = includeUriToPath(uri);
    const normalized = path.replace(/\\/g, '/');
    const parts = normalized.split('/').filter(Boolean);

    return parts[parts.length - 1] ?? uri;
}

/**
 * Формирует сигнатуру Pawn-функции.
 */
export function formatIncludeSignature(
    symbol: PawnWorkspaceIncludeSymbol
): string {
    const parameters = symbol.params.map((parameter) => {
        const parts: string[] = [];

        if (parameter.is_const) {
            parts.push('const');
        }

        if (parameter.tag) {
            parts.push(`${parameter.tag}:`);
        }

        if (parameter.is_ref) {
            parts.push('&');
        }

        parts.push(parameter.name);

        if (parameter.dimensions > 0) {
            parts.push('[]'.repeat(parameter.dimensions));
        }

        if (parameter.is_variadic) {
            parts.push('...');
        }

        return parts.join(' ');
    });

    return `${symbol.name}(${parameters.join(', ')})`;
}
