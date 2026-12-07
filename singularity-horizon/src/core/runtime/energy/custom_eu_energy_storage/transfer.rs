//! 从 `custom_eu_energy_storage.rs` 拆出来的“整数 EU 的进出”和“带小数的进出”两段（每个文件不超过 600 行），内容没有变。
//! Java: core/runtime/energy/CustomEUEnergyStorage.java 的 `receive`、`extract`、
//!       `consumeEnergyInternal`、`generateEnergyInternal`、`scexGenerateEnergy`、`scexConsumeEnergy`、
//!       `scexTransferFe`

use crate::core::runtime::energy::engine::EnergyAmount;
use crate::core::runtime::energy::fe_ledger;

use super::{CustomEuEnergyStorage, EuStorageError};

impl CustomEuEnergyStorage {
    // ------------------------------------------------------------ 整数 EU 的进出

    /// 从外面收电：受 `max_receive` 和剩余整数空间限制。返回收下的量。
    /// Java: `receive(maxReceive, simulate)`
    pub fn receive(&mut self, max_receive: i64, simulate: bool) -> i64 {
        if max_receive <= 0 {
            return 0;
        }
        // Java 这里不防 `this.maxReceive` 为负（只有构造函数能传进负数）；负的上限按 0 处理。
        let received = self
            .whole_room()
            .min(self.max_receive.min(max_receive))
            .max(0);
        if !simulate {
            self.set_whole(self.energy.whole() + received);
        }
        received
    }

    /// 向外送电：受 `max_extract` 和余额限制；输出被红石关掉时为 0。返回送出的量。
    /// Java: `extract(maxExtract, simulate)`
    pub fn extract(&mut self, max_extract: i64, simulate: bool) -> i64 {
        if max_extract <= 0 || !self.output_enabled {
            return 0;
        }
        let extracted = self
            .energy
            .whole()
            .min(self.max_extract.min(max_extract))
            .max(0);
        if !simulate {
            self.set_whole(self.energy.whole() - extracted);
        }
        extracted
    }

    /// 只有电源才给。Java: `extractPowerForConsumer(amount, simulate)`
    #[inline]
    pub fn extract_power_for_consumer(&mut self, amount: i64, simulate: bool) -> i64 {
        if !self.is_power_source {
            return 0;
        }
        self.extract(amount, simulate)
    }

    /// 机器自己用电：不受 `max_extract` 和输出开关限制。返回用掉的量。
    /// Java: `consumeEnergyInternal(amount, simulate)` / `useEnergy`
    pub fn consume_energy_internal(&mut self, amount: i64, simulate: bool) -> i64 {
        if amount <= 0 {
            return 0;
        }
        let consumed = self.energy.whole().min(amount);
        if !simulate {
            self.set_whole(self.energy.whole() - consumed);
        }
        consumed
    }

    /// 机器自己发电：不受 `max_receive` 限制，只受剩余整数空间限制。返回存下的量。
    /// Java: `generateEnergyInternal(amount, simulate)` / `generateEnergy`
    pub fn generate_energy_internal(&mut self, amount: i64, simulate: bool) -> i64 {
        if amount <= 0 {
            return 0;
        }
        let generated = self.whole_room().min(amount);
        if !simulate {
            self.set_whole(self.energy.whole() + generated);
        }
        generated
    }

    // ------------------------------------------------------------ 带小数的进出

    /// 带小数的发电，只有归电网管的储能能用。返回存下的量。Java: `scexGenerateEnergy(amount, simulate)`
    pub fn generate_energy_exact(
        &mut self,
        amount: EnergyAmount,
        simulate: bool,
    ) -> Result<EnergyAmount, EuStorageError> {
        if !self.network_controlled {
            return Err(EuStorageError::NotNetworkControlled);
        }
        let generated = amount.min(self.exact_room());
        if !simulate && !generated.is_zero() {
            self.replace_energy(self.energy.try_add(generated)?);
        }
        Ok(generated)
    }

    /// 带小数的用电，只有归电网管的储能能用。返回用掉的量。Java: `scexConsumeEnergy(amount, simulate)`
    pub fn consume_energy_exact(
        &mut self,
        amount: EnergyAmount,
        simulate: bool,
    ) -> Result<EnergyAmount, EuStorageError> {
        if !self.network_controlled {
            return Err(EuStorageError::NotNetworkControlled);
        }
        let paid = amount.min(self.energy);
        if !simulate && !paid.is_zero() {
            self.replace_energy(self.energy.try_sub(paid)?);
        }
        Ok(paid)
    }

    /// 按 FE 精确加减余额（4 FE = 1 EU）。准入、速率和朝向由调用方（账本）负责，这里只做算术：
    /// 收电不检查容量，除非有托管；扣成负数是错误。
    /// Java: `scexTransferFe(fe, receive)`
    pub fn transfer_fe(&mut self, fe: i32, receive: bool) -> Result<(), EuStorageError> {
        let value = fe_ledger::eu(fe).ok_or(EuStorageError::NegativeFe)?;
        if receive && self.reserved != 0 && value > self.exact_room() {
            return Err(EuStorageError::EscrowRoom);
        }
        let updated = if receive {
            self.energy.try_add(value)?
        } else {
            self.energy.try_sub(value)?
        };
        self.replace_energy(updated);
        Ok(())
    }
}
