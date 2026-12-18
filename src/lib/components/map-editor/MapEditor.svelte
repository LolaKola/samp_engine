          onDeleteMany={removeSceneObjects}
          onSetParent={setSceneObjectsParent}
          onDetach={detachSceneObjects}
        />
      </div>
    </div>

    <Inspector
      selectedObject={displayedSelectedObject}
      selectedCount={$selectedSceneObjectIds.length || (selectedObject ? 1 : 0)}
      canEditSelection={$selectedSceneObjectIds.length > 0
        ? $sceneObjects.some((object) => $selectedSceneObjectIds.includes(object.id) && !object.locked)
        : Boolean(selectedObject && !selectedObject.locked)}
      onResetAllTransforms={resetSelectedAllTransforms}
    />

    {#if showTexturePicker}
      <TexturePickerModal
        gtaRoot={$appSettings.gta_sa_path}
        txdName={pickerTxdName}
        onApply={handleApplyTexture}
        onClose={() => {
          showTexturePicker = false;