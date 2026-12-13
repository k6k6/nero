//! Vimscript compound assignment operator execution (`+=`, `-=`, `*=`, `/=`, `%=`, `.=`)
//! (`src/nvim/eval/executor.c`).
#![forbid(unsafe_code)]

use crate::errors::*;
use crate::eval::typval::{
    TvValue, TypVal, VarType, tv_clear, tv_get_number, tv_get_string, tv_get_string_buf,
    tv_list_copy, tv_list_extend,
};
use crate::eval::{grow_string_tv, num_divide, num_modulus};
use crate::message::semsg;
use crate::regexp::NUMBUFLEN;
use crate::strings::concat_str;
use std::ffi::CStr;

fn tv_op_blob(tv1: &mut TypVal, tv2: &TypVal, op: u8) -> bool {
    if op != b'+' || tv2.var_type() != VarType::VarBlob {
        return false;
    }

    let Some(b2) = tv2.value.blob().rc() else {
        return true;
    };

    let Some(b1_ref) = tv1.value.blob().rc() else {
        b2.bv_refcount.set(b2.bv_refcount.get() + 1);
        tv1.value = crate::eval::typval::TvValue::Blob(crate::eval::typval::BlobId::from(b2));
        return true;
    };

    if !b2.bv_ga.borrow().is_empty() {
        if std::rc::Rc::ptr_eq(&b1_ref, &b2) {
            let copy = b1_ref.bv_ga.borrow().clone();
            b1_ref.bv_ga.borrow_mut().extend_from_slice(&copy);
        } else {
            b1_ref
                .bv_ga
                .borrow_mut()
                .extend_from_slice(&b2.bv_ga.borrow());
        }
    }

    true
}

fn tv_op_list(tv1: &mut TypVal, tv2: &TypVal, op: u8) -> bool {
    if op != b'+' || tv2.var_type() != VarType::VarList {
        return false;
    }

    let Some(l2) = tv2.value.list_opt() else {
        return true;
    };

    if let Some(l1) = tv1.value.list_opt() {
        tv_list_extend(l1, Some(l2), None);
    } else {
        // Make a copy, "tv1" must not become the same List as "tv2".
        let copied = tv_list_copy(None, Some(l2), false, 0);
        tv1.value = crate::eval::typval::TvValue::List(crate::eval::typval::ListId::from(copied));
    }

    true
}

fn tv_op_number(tv1: &mut TypVal, tv2: &TypVal, op: u8) -> bool {
    let mut n = tv_get_number(&*tv1);

    if tv2.var_type() == VarType::VarFloat {
        let mut f = n as f64;
        if op == b'%' {
            return false;
        }
        let rhs = tv2.value.float();
        match op {
            b'+' => f += rhs,
            b'-' => f -= rhs,
            b'*' => f *= rhs,
            b'/' => f /= rhs,
            _ => {}
        }
        tv_clear(tv1);

        tv1.value = TvValue::Float(f);
    } else {
        let rhs = tv_get_number(tv2);

        match op {
            b'+' => n = n.wrapping_add(rhs),
            b'-' => n = n.wrapping_sub(rhs),
            b'*' => n = n.wrapping_mul(rhs),
            b'/' => {
                n = num_divide(n, rhs);
            }
            b'%' => {
                n = num_modulus(n, rhs);
            }
            _ => {}
        }
        tv_clear(tv1);

        tv1.value = TvValue::Number(n);
    }

    true
}

fn tv_op_string(tv1: &mut TypVal, tv2: &TypVal) -> bool {
    if tv2.var_type() == VarType::VarFloat {
        return false;
    }

    {
        let mut numbuf = [0u8; NUMBUFLEN];
        let s2 = tv_get_string_buf(tv2, &mut numbuf);
        if grow_string_tv(&mut *tv1, s2.to_bytes()) {
            return true;
        }

        let tvs = tv_get_string(&*tv1);
        let s = concat_str(tvs.to_bytes(), s2.to_bytes());
        tv1.value = crate::eval::typval::TvValue::from_cstring(s);
    }

    true
}

fn tv_op_nr_or_string(tv1: &mut TypVal, tv2: &TypVal, op: u8) -> bool {
    if tv2.var_type() == VarType::VarList {
        return false;
    }
    if matches!(op, b'+' | b'-' | b'*' | b'/' | b'%') {
        tv_op_number(tv1, tv2, op)
    } else {
        tv_op_string(tv1, tv2)
    }
}

fn tv_op_float(tv1: &mut TypVal, tv2: &TypVal, op: u8) -> bool {
    if op == b'%'
        || op == b'.'
        || !matches!(
            tv2.var_type(),
            VarType::VarFloat | VarType::VarNumber | VarType::VarString
        )
    {
        return false;
    }

    let f = if tv2.var_type() == VarType::VarFloat {
        tv2.value.float()
    } else {
        (tv_get_number(tv2)) as f64
    };

    match op {
        b'+' => *tv1.value.float_mut() += f,
        b'-' => *tv1.value.float_mut() -= f,
        b'*' => *tv1.value.float_mut() *= f,
        b'/' => *tv1.value.float_mut() /= f,
        _ => {}
    }

    true
}

/// Execute compound assignment `tv1 <op>= tv2` (`eexe_mod_op`).
pub fn eexe_mod_op(tv1: &mut TypVal, tv2: &TypVal, op: &CStr) -> bool {
    let op_byte = op.to_bytes().first().copied().unwrap_or(0);

    if tv2.var_type() == VarType::VarFunc
        || tv2.var_type() == VarType::VarDict
        || (matches!(tv2.var_type(), VarType::VarBool | VarType::VarSpecial) && op_byte == b'.')
    {
        semsg!(E_LETWRONG, op);
        return false;
    }

    let retval = match tv1.var_type() {
        VarType::VarDict
        | VarType::VarFunc
        | VarType::VarPartial
        | VarType::VarBool
        | VarType::VarSpecial => false,
        VarType::VarBlob => tv_op_blob(tv1, tv2, op_byte),
        VarType::VarList => tv_op_list(tv1, tv2, op_byte),
        VarType::VarNumber | VarType::VarString => tv_op_nr_or_string(tv1, tv2, op_byte),
        VarType::VarFloat => tv_op_float(tv1, tv2, op_byte),
        VarType::VarUnknown => std::process::abort(),
    };

    if !retval {
        semsg!(E_LETWRONG, op);
    }

    retval
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_and_float_mod_ops() {
        let mut tv1 = TypVal {
            v_lock: 0,
            value: TvValue::Number(10),
        };
        let tv2 = TypVal {
            v_lock: 0,
            value: TvValue::Number(5),
        };
        assert!(eexe_mod_op(&mut tv1, &tv2, c"+"));
        assert_eq!(tv1.value.number(), 15);
        assert!(eexe_mod_op(&mut tv1, &tv2, c"*"));
        assert_eq!(tv1.value.number(), 75);
    }
}
