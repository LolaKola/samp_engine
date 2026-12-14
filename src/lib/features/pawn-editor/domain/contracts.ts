/**
 * Domain contracts для Pawn Editor и Rust Pawn Language Services.
 * SourcePosition и SourceRange используют UTF-16 координаты редактора.
 */

export type PawnCompletionItem = {
    label: string;
    kind: string;
    detail?: string | null;
    insert_text: string;
    is_external: boolean;
  };

export type SourcePosition = {
    line: number;
    character: number;
  };

export type SourceRange = {
    start: SourcePosition;
    end: SourcePosition;
  };

export type PawnDiagnosticSeverity =
    | 'error'
    | 'warning'
    | 'information'
    | 'hint';

export type PawnDiagnosticLocation = {
    uri: string;
    range: SourceRange;
  };

export type PawnDiagnostic = {
    severity: PawnDiagnosticSeverity;
    source: string;
    code: string;
    message: string;
    location?: PawnDiagnosticLocation | null;
  };

export type PawnSyntaxToken = {
    range: SourceRange;
    kind: string;
  };

export type PawnDocumentAnalysis = {
    diagnostics: PawnDiagnostic[];
    syntax_tokens: PawnSyntaxToken[];
  };

export type PawnSyntaxSegment = {
    text: string;
    kind: string;
  };

export type PawnDefinition = {
    name: string;
    uri: string;
    range: SourceRange;
    is_external: boolean;
  };

export type PawnHover = {
    name: string;
    contents: string;
    range: SourceRange;
    definition?: PawnDefinition | null;
  };

export type PawnReference = {
    uri: string;
    range: SourceRange;
    is_declaration: boolean;
    is_external: boolean;
  };

export type PawnWorkspaceSymbol = {
    name: string;
    uri: string;
    kind: string;
    detail?: string | null;
    range: SourceRange;
    selection_range: SourceRange;
    is_external: boolean;
  };

export type PawnProjectIndexReport = {
    scanned_files: number;
    indexed_files: number;
    unchanged_files: number;
    added_files: number;
    changed_files: number;
    removed_files: number;
    failed_files: number;
    elapsed_ms: number;
    issues: string[];
  };

export type PawnEditorDocument = {
  path:string;
  relativePath:string;
  uri:string;
  name:string;
  source:string;
  savedSource:string;
  version:number;
  isDirty:boolean;
};

export type PawnDocumentSnapshot = Pick<
  PawnEditorDocument,
  'path' | 'source' | 'version'
>;
