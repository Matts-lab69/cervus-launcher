use crate::infra::errors::InfraError;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
    QueryInformationJobObject, TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
};

pub(super) struct ProcessJob(OwnedHandle);

impl ProcessJob {
    pub(super) fn assign(child: &Child) -> Result<Self, InfraError> {
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            return Err(last_error());
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw.cast()) };
        let assigned = unsafe {
            AssignProcessToJobObject(handle.as_raw_handle().cast(), child.as_raw_handle().cast())
        };
        if assigned == 0 {
            return Err(last_error());
        }
        Ok(Self(handle))
    }

    pub(super) fn active_processes(&self) -> Result<u32, InfraError> {
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        let queried = unsafe {
            QueryInformationJobObject(
                self.0.as_raw_handle().cast(),
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                std::mem::size_of_val(&info) as u32,
                std::ptr::null_mut(),
            )
        };
        if queried == 0 {
            return Err(last_error());
        }
        Ok(info.ActiveProcesses)
    }

    pub(super) fn terminate(&self) -> Result<(), InfraError> {
        let terminated = unsafe { TerminateJobObject(self.0.as_raw_handle().cast(), 1) };
        if terminated == 0 {
            return Err(last_error());
        }
        Ok(())
    }
}

fn last_error() -> InfraError {
    InfraError::LaunchFailed(std::io::Error::last_os_error().to_string())
}
