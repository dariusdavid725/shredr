use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use windows::{
    Win32::{System::Com::*, UI::Shell::*},
    core::*,
};

#[implement(IFileOperationProgressSink)]
struct BinOnly {
    moved: Arc<AtomicBool>,
    path: std::path::PathBuf,
    expected: shredr_core::CleanableArtifact,
    changed: Arc<AtomicBool>,
}

#[allow(non_snake_case, unused_variables)]
impl IFileOperationProgressSink_Impl for BinOnly_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, hrresult: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(
        &self,
        dwflags: u32,
        psiitem: Ref<IShellItem>,
        psznewname: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        dwflags: u32,
        psiitem: Ref<IShellItem>,
        psznewname: &PCWSTR,
        hrrename: HRESULT,
        psinewlycreated: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PreMoveItem(
        &self,
        dwflags: u32,
        psiitem: Ref<IShellItem>,
        psidestinationfolder: Ref<IShellItem>,
        psznewname: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        dwflags: u32,
        psiitem: Ref<IShellItem>,
        psidestinationfolder: Ref<IShellItem>,
        psznewname: &PCWSTR,
        hrmove: HRESULT,
        psinewlycreated: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PreCopyItem(
        &self,
        dwflags: u32,
        psiitem: Ref<IShellItem>,
        psidestinationfolder: Ref<IShellItem>,
        psznewname: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        dwflags: u32,
        psiitem: Ref<IShellItem>,
        psidestinationfolder: Ref<IShellItem>,
        psznewname: &PCWSTR,
        hrcopy: HRESULT,
        psinewlycreated: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PreDeleteItem(&self, dwflags: u32, psiitem: Ref<IShellItem>) -> Result<()> {
        // The Shell may queue work after DeleteItem. Check again at its last cancellable callback.
        if !matches!(shredr_core::unchanged(&self.path, &self.expected), Ok(true)) {
            self.changed.store(true, Ordering::Release);
            return Err(Error::from_hresult(HRESULT(0x80004004u32 as i32)));
        }
        if dwflags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            return Err(Error::from_hresult(HRESULT(0x80004004u32 as i32)));
        }
        Ok(())
    }
    fn PostDeleteItem(
        &self,
        dwflags: u32,
        psiitem: Ref<IShellItem>,
        hrdelete: HRESULT,
        psinewlycreated: Ref<IShellItem>,
    ) -> Result<()> {
        hrdelete.ok()?;
        self.moved
            .store(!psinewlycreated.is_null(), Ordering::Release);
        Ok(())
    }
    fn PreNewItem(
        &self,
        dwflags: u32,
        psidestinationfolder: Ref<IShellItem>,
        psznewname: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        dwflags: u32,
        psidestinationfolder: Ref<IShellItem>,
        psznewname: &PCWSTR,
        psztemplatename: &PCWSTR,
        dwfileattributes: u32,
        hrnew: HRESULT,
        psinewitem: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, iworktotal: u32, iworksofar: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

pub fn recycle(
    path: &Path,
    expected: &shredr_core::CleanableArtifact,
) -> std::result::Result<(), String> {
    let root = path.ancestors().last().ok_or("Missing drive")?;
    let drive = HSTRING::from(root.as_os_str());
    // DRIVE_FIXED excludes mapped network drives and removable media.
    if unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(&drive) } != 3 {
        return Err("Only fixed local drives support cleanup".into());
    }
    let expected = expected.clone();
    let path = path.to_owned();
    let changed = Arc::new(AtomicBool::new(false));
    let name = HSTRING::from(path.as_os_str());
    // Each operation runs on a dedicated STA thread. Release COM objects before uninitializing.
    std::thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        let result = (|| -> Result<bool> {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
            op.SetOperationFlags(
                FOFX_RECYCLEONDELETE
                    | FOFX_EARLYFAILURE
                    | FOF_NO_UI
                    | FOFX_NOCOPYHOOKS
                    | FOF_WANTNUKEWARNING,
            )?;
            let item: IShellItem = SHCreateItemFromParsingName(&name, None)?;
            let moved = Arc::new(AtomicBool::new(false));
            let sink: IFileOperationProgressSink = BinOnly {
                moved: moved.clone(),
                path,
                expected,
                changed: changed.clone(),
            }
            .into();
            op.DeleteItem(&item, &sink)?;
            op.PerformOperations()?;
            Ok(!op.GetAnyOperationsAborted()?.as_bool() && moved.load(Ordering::Acquire))
        })();
        CoUninitialize();
        if changed.load(Ordering::Acquire) {
            return Err(
                "Folder changed or became inaccessible while waiting for Windows. Scan again."
                    .into(),
            );
        }
        match result {
            Ok(true) => Ok(()),
            Ok(false) => Err(
                "Windows did not confirm recycling. Check the original folder and Recycle Bin."
                    .into(),
            ),
            Err(e) => Err(e.to_string()),
        }
    })
    .join()
    .map_err(|_| "Recycle worker stopped")?
}
