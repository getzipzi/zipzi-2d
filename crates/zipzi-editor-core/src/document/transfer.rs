use super::*;

pub struct HostedExport {
    host: crate::RuntimeHost,
    capture: zipzi_runtime::ExportCapture,
    preparation: Option<zipzi_project::TransferReservation>,
}

impl HostedExport {
    pub fn spine_issues(&self) -> &[zipzi_project::SpineIssue] {
        self.capture.snapshot().spine_issues()
    }

    pub fn prepare_spine(mut self, control: &zipzi_sdk::ConversionControl) -> Result<Self> {
        control.check()?;
        let snapshot = self.capture.snapshot();
        let lease = self
            .host
            .read()
            .reserve_transfer(snapshot.spine_preparation_workspace())?;
        snapshot.prepare_spine(|| !control.is_cancelled())?;
        self.preparation = Some(lease);
        Ok(self)
    }

    pub fn publish(
        self,
        format: crate::TransferFormat,
        path: &Path,
        options: crate::TransferPublishOptions,
    ) -> Result<zipzi_runtime::ExportReceipt> {
        let Self {
            host,
            capture,
            preparation,
        } = self;
        let client = host.client_id();
        let work = host.write().start_captured_export(
            client,
            capture,
            path,
            format,
            options.allow_loss,
        )?;
        let job = work.job_id();
        let completion = work.run_with_stack("zipzi-export", 8 * 1024 * 1024);
        let mut runtime = host.write();
        runtime
            .complete(completion)
            .map_err(|_| anyhow!("Export completion belongs to another host"))?;
        let result = runtime
            .job(client, job)?
            .result
            .clone()
            .ok_or_else(|| anyhow!("Export did not complete"))?;
        runtime.release_job(client, job)?;
        drop(preparation);
        match result? {
            zipzi_runtime::JobValue::Exported(receipt) => Ok(receipt),
            _ => Err(anyhow!("Expected an export receipt")),
        }
    }
}

impl Document {
    pub(crate) fn export_canvas(&self) -> Result<crate::ExportCanvas> {
        let mut frame = zipzi_core::DrawableFrame::default();
        let status = zipzi_core::evaluation::evaluate_frame_including_hidden(
            &*self.model(),
            &Default::default(),
            &mut frame,
        );
        ensure!(status.is_ok(), "{}", status.message);
        let settings = self.export_settings();
        let canvas = zipzi_core::geometry::finite_export_canvas(
            settings,
            frame
                .drawables
                .iter()
                .flat_map(|d| d.positions.iter().copied()),
        )
        .map_err(|s| anyhow!("{}", s.message))?;
        Ok(crate::ExportCanvas::new(settings, canvas))
    }
    pub(crate) fn remember_export_settings(
        &mut self,
        settings: zipzi_core::ExportSettings,
    ) -> Result<()> {
        self.finish_edit()?;
        if settings == self.export_settings() {
            return Ok(());
        }
        let mut edit = self.session.begin_draft("Export settings", None)?;
        edit.replace_export_settings(settings)?;
        edit.commit_to(&mut self.session)?;
        self.session.acknowledge_receipts();
        self.pristine_blank = None;
        self.invalidate_projection(false);
        Ok(())
    }
    pub fn transfer_snapshot(&self) -> Result<zipzi_project::TransferSnapshot> {
        Ok(self.session.transfer_snapshot()?)
    }
    pub fn capture_export(&self) -> Result<HostedExport> {
        Ok(HostedExport {
            host: self.runtime_host(),
            capture: self.session.capture_export()?,
            preparation: None,
        })
    }
    pub fn import_cubism(path: &Path) -> Result<(Self, Vec<String>)> {
        let (mut document, notices) = Self::load_document(
            path,
            Some(zipzi_contract::kernel_wire::ImportFormat::Cubism),
        )?;
        document.import_name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
        Ok((document, notices))
    }
}
