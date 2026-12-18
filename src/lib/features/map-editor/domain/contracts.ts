/** Контракты данных Map Editor и GTA San Andreas Asset Browser. */
export type AssetLists = {
  objects: string[];
  vehicles: string[];
  peds: string[];
};

/** Информация о растере, доступном в TXD. */
export type TxdRaster = {
  name: string;
  width: number;
  height: number;
};
