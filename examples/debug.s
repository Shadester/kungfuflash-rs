; Prints a message over USB, then echoes what the host sends.
; RUN/STOP returns to BASIC.
;
;   cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ examples/debug.s -o debug.prg
;   kff run debug.prg --monitor --petscii

USB_STATUS = $de09      ; bit 7: byte received, bit 6: ready to send
USB_DATA   = $de0a
CHROUT     = $ffd2
STOP       = $ffe1

        ldx #0
print:  lda message,x
        beq echo
        jsr usb_put
        inx
        bne print

echo:   jsr STOP
        beq done
        bit USB_STATUS
        bpl echo        ; nothing received
        lda USB_DATA
        jsr CHROUT
        jsr usb_put
        jmp echo
done:   rts

; Send A over USB. Keeps A and X.
usb_put:
        bit USB_STATUS
        bvc usb_put
        sta USB_DATA
        rts

message:
        .byte "hello from the c64", 13, 0   ; lower case is plain ASCII on the wire
