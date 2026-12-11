export type AssetKind =
  | 'model'
  | 'texture_dictionary'
  | 'collision'
  | 'ipl'
  | 'ide'
  | 'image'
  | 'pawn_script'
  | 'include'
  | 'audio';

export type AssetSource =
  | {
      type: 'file';
      relative_path: string;
    }
  | {
      type: 'img';
      archive_path: string;
      entry_name: string;
      offset: number;
      size: number;
    };

export type AssetEntry = {
  id: string;
  source_id: number;
  name: string;
  format: string;
  kind: AssetKind;
  source: AssetSource;
  size_bytes: number | null;
  modified_unix_ms: number | null;
  model_id: number | null;
  txd_name: string | null;
  category: string | null;
};

export type AssetCatalogRoot = {
  id: number;
  label: string;
  path: string;
  asset_count: number;
};

export type AssetCatalog = {
  root: string;
  roots: AssetCatalogRoot[];
  assets: AssetEntry[];
  scanned_files: number;
  scanned_archives: number;
  truncated: boolean;
  warnings: string[];
};

export type KindFilter = 'all' | AssetKind;

export type AssetGridState =
  | 'loading'
  | 'unavailable'
  | 'empty'
  | 'ready';

export type AssetKindOption = {
  value: KindFilter;
  label: string;
};

export const ASSET_KIND_OPTIONS: readonly AssetKindOption[] = [
  { value: 'all', label: 'Все ресурсы' },
  { value: 'model', label: '3D-модели' },
  { value: 'texture_dictionary', label: 'TXD-текстуры' },
  { value: 'collision', label: 'COL-коллизии' },
  { value: 'ipl', label: 'IPL-карты' },
  { value: 'ide', label: 'IDE-данные' },
  { value: 'image', label: 'Изображения' },
  { value: 'pawn_script', label: 'Pawn-скрипты' },
  { value: 'include', label: 'Includes' },
  { value: 'audio', label: 'Аудио' }
];