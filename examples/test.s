; A test that reports to `kff test`: any text, then 0 and a result.
; Result 0 is a pass; anything else is a failure.
;
;   cl65 -t c64 -C c64-asm.cfg -u __EXEHDR__ examples/test.s -o test.prg
;   kff test test.prg

USB_STATUS = $de09      ; bit 7: byte received, bit 6: ready to send
USB_DATA   = $de0a

        ldx #0
print:  lda message,x
        beq check
        jsr usb_put
        inx
        bne print

check:  ldy #1          ; the number of the check, to report if it fails
        lda #200
        clc
        adc #100
        bcc finish      ; 300 needs the carry
        iny
        cmp #44
        bne finish
        ldy #0          ; all passed

finish: lda #0
        jsr usb_put
        tya
        jsr usb_put
        rts

; Send A over USB. Keeps A, X and Y.
usb_put:
        bit USB_STATUS
        bvc usb_put
        sta USB_DATA
        rts

message:
        .byte "testing 8-bit addition", 10, 0
